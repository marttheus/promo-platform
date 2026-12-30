//! Vigia: thread de fundo que varre as fontes no intervalo configurado e avisa
//! por notificação do Windows o que for novo. Usa uma conexão própria ao banco
//! (WAL), para a janela continuar respondendo durante a varredura.

use chrono::{DateTime, Utc};
use promo_fontes::Cliente;
use promo_motor::{Achado, Opcoes, varrer_telegram};
use promo_store::Store;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use crate::popup;
use tauri::{AppHandle, Emitter};

pub const INTERVALO_PADRAO_MIN: u64 = 2;
pub const INTERVALO_MIN: u64 = 1;
pub const INTERVALO_MAX: u64 = 60;
/// Espera antes da primeira varredura, para a janela abrir sem disputar a rede.
const ATRASO_INICIAL: Duration = Duration::from_secs(5);

pub enum Ordem {
    /// Varre agora (mesmo pausado).
    Agora,
    /// Pausa ou intervalo mudaram: relê a configuração.
    Recarregar,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    pub rodando: bool,
    pub pausado: bool,
    pub intervalo_min: u64,
    pub ultima: Option<DateTime<Utc>>,
    pub proxima: Option<DateTime<Utc>>,
    pub resumo: String,
    pub canais_ok: usize,
    pub falhas: Vec<(String, String)>,
    pub novos_na_ultima: usize,
    /// Busca nas lojas (via Pelando).
    pub busca_ativa: bool,
    pub busca_intervalo_min: u64,
    pub busca_ultima: Option<DateTime<Utc>>,
}

/// Canais do Telegram usam o cliente de sempre; a busca nas lojas se identifica como o app.
pub struct Clientes {
    pub telegram: Cliente,
    pub lojas: Cliente,
}

pub const BUSCA_INTERVALO_PADRAO_MIN: u64 = 30;
pub const BUSCA_INTERVALO_MIN: u64 = 15;
pub const BUSCA_INTERVALO_MAX: u64 = 24 * 60;

/// Busca nas lojas ligada? Padrão: sim.
pub fn busca_lojas(store: &Store) -> bool {
    store.config("busca_lojas").ok().flatten().as_deref() != Some("0")
}

pub fn busca_intervalo_min(store: &Store) -> u64 {
    store
        .config("busca_intervalo_min")
        .ok()
        .flatten()
        .and_then(|v| v.parse().ok())
        .unwrap_or(BUSCA_INTERVALO_PADRAO_MIN)
        .clamp(BUSCA_INTERVALO_MIN, BUSCA_INTERVALO_MAX)
}

pub struct Controle {
    tx: Sender<Ordem>,
    pub status: Arc<Mutex<Status>>,
}

impl Controle {
    pub fn enviar(&self, o: Ordem) {
        let _ = self.tx.send(o);
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

/// Som configurado para o pop-up; `None` = sem som. Padrão: o primeiro ("plim").
pub fn som(store: &Store) -> Option<String> {
    match store.config("som_alerta").ok().flatten() {
        Some(s) if s == popup::SEM_SOM => None,
        Some(s) if popup::SONS.iter().any(|(n, _)| *n == s) => Some(s),
        _ => Some(popup::SONS[0].0.to_string()),
    }
}

pub fn pausado(store: &Store) -> bool {
    store.config("pausado").ok().flatten().as_deref() == Some("1")
}

pub fn intervalo_min(store: &Store) -> u64 {
    store
        .config("intervalo_min")
        .ok()
        .flatten()
        .and_then(|v| v.parse().ok())
        .unwrap_or(INTERVALO_PADRAO_MIN)
        .clamp(INTERVALO_MIN, INTERVALO_MAX)
}

pub fn iniciar(app: AppHandle, db: PathBuf) -> Result<Controle, promo_store::ErroStore> {
    let store = Store::abrir(&db)?;
    let (tx, rx) = mpsc::channel();
    let status = Arc::new(Mutex::new(Status::default()));
    let st = status.clone();
    std::thread::Builder::new()
        .name("vigia".into())
        .spawn(move || {
            let clientes = Clientes { telegram: Cliente::default(), lojas: Cliente::identificado() };
            let mut ultima_busca: Option<Instant> = None;
            let mut proxima = Instant::now() + ATRASO_INICIAL;
            loop {
                let pausado = pausado(&store);
                let intervalo = Duration::from_secs(intervalo_min(&store) * 60);
                proxima = proxima.min(Instant::now() + intervalo);
                let (busca_ativa, busca_int) = (busca_lojas(&store), busca_intervalo_min(&store));
                atualizar(&app, &st, |s| {
                    s.busca_ativa = busca_ativa;
                    s.busca_intervalo_min = busca_int;
                    s.pausado = pausado;
                    s.intervalo_min = intervalo.as_secs() / 60;
                    s.proxima = (!pausado).then(|| Utc::now() + (proxima - Instant::now().min(proxima)));
                });
                let manual = match rx.recv_timeout(proxima.saturating_duration_since(Instant::now())) {
                    Ok(Ordem::Agora) => true,
                    Ok(Ordem::Recarregar) => continue,
                    Err(RecvTimeoutError::Timeout) => false,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                proxima = Instant::now() + intervalo;
                if pausado && !manual {
                    continue;
                }
                rodada(&app, &st, &store, &clientes, manual, &mut ultima_busca, &db);
            }
        })
        .expect("criar a thread do vigia");
    Ok(Controle { tx, status })
}

fn atualizar(app: &AppHandle, st: &Mutex<Status>, f: impl FnOnce(&mut Status)) {
    let copia = {
        let Ok(mut s) = st.lock() else { return };
        f(&mut s);
        s.clone()
    };
    let _ = app.emit("status", &copia);
}

/// Uma rodada: canais sempre; busca nas lojas se ligada e se já passou o intervalo dela
/// (ou se foi pedida na mão). Notifica tudo que for novo junto.
fn rodada(app: &AppHandle, st: &Mutex<Status>, store: &Store, clientes: &Clientes, manual: bool, ultima_busca: &mut Option<Instant>, db: &Path) {
    atualizar(app, st, |s| s.rodando = true);
    let agora = Utc::now();
    let mut rels = Vec::new();
    let mut erros = Vec::new();
    let tem_canais = store.listar_canais().map(|c| !c.is_empty()).unwrap_or(false);
    if tem_canais {
        match varrer_telegram(store, &clientes.telegram, agora, Opcoes::default()) {
            Ok(r) => rels.push(r),
            Err(e) => erros.push(format!("erro no banco: {e}")),
        }
    }
    let busca_cfg = busca_lojas(store);
    let intervalo = Duration::from_secs(busca_intervalo_min(store) * 60);
    let vez_da_busca = busca_cfg && (manual || ultima_busca.is_none_or(|t| t.elapsed() >= intervalo));
    let mut buscou = false;
    if vez_da_busca {
        *ultima_busca = Some(Instant::now());
        buscou = true;
        match promo_motor::varrer_buscas(store, &clientes.lojas, agora, Opcoes::default()) {
            Ok(r) => rels.push(r),
            Err(e) => erros.push(format!("erro no banco: {e}")),
        }
    }

    let mut novos: Vec<&Achado> = rels.iter().flat_map(|r| r.alertas_novos()).collect();
    // O pop-up só mostra os primeiros: os mais quentes na frente (cupom vale como quente).
    novos.sort_by_key(|a| a.disparo.nivel.unwrap_or(promo_core::Nivel::Quente));
    if !novos.is_empty() {
        popup::mostrar(app, novos.iter().map(|a| popup::item_de(a, agora)).collect());
        if let Some(s) = som(store) {
            popup::tocar(&s);
        }
        let _ = app.emit("alertas-novos", novos.len());
        // Envia para o Discord em thread separada; falha não bloqueia nem derruba a rodada.
        let mensagens: Vec<String> = novos
            .iter()
            .map(|a| {
                crate::discord::formatar_mensagem(
                    &a.disparo.titulo,
                    a.disparo.preco,
                    a.disparo.nivel,
                    &a.disparo.motivo,
                    &a.link,
                )
            })
            .collect();
        crate::discord::notificar_em_fundo(store, mensagens, db);
    }
    crate::contador::mostrar(app, store.nao_vistos().unwrap_or(0));
    let n_novos = novos.len();
    let canais_ok = rels.first().filter(|_| tem_canais).map_or(0, |r| r.canais_ok.len());
    let falhas: Vec<(String, String)> = rels.iter().flat_map(|r| r.falhas.clone()).collect();
    let mut resumo: Vec<String> = rels.iter().map(|r| r.resumo()).collect();
    resumo.extend(erros);
    if !tem_canais && !buscou {
        resumo.push("nenhum canal cadastrado".into());
    }
    atualizar(app, st, |s| {
        s.rodando = false;
        s.ultima = Some(agora);
        s.canais_ok = canais_ok;
        s.falhas = falhas;
        s.novos_na_ultima = n_novos;
        s.resumo = resumo.join(" || ");
        if buscou {
            s.busca_ultima = Some(agora);
        }
        s.busca_ativa = busca_cfg;
    });
}
