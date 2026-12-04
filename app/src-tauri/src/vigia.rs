//! Vigia: thread de fundo que varre as fontes no intervalo configurado e avisa
//! por notificação do Windows o que for novo. Usa uma conexão própria ao banco
//! (WAL), para a janela continuar respondendo durante a varredura.

use chrono::{DateTime, Utc};
use promo_fontes::Cliente;
use promo_motor::{Achado, Opcoes, varrer_telegram};
use promo_store::Store;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;

pub const INTERVALO_PADRAO_MIN: u64 = 2;
pub const INTERVALO_MIN: u64 = 1;
pub const INTERVALO_MAX: u64 = 60;
/// Espera antes da primeira varredura, para a janela abrir sem disputar a rede.
const ATRASO_INICIAL: Duration = Duration::from_secs(5);
/// Notificações individuais por rodada; o resto vira um resumo.
pub const MAX_NOTIFICACOES: usize = 3;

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

/// Sons de notificação do Windows. Sem som escolhido o toast sai mudo, então o padrão é "Default".
pub const SONS: [&str; 5] = ["Default", "IM", "Mail", "Reminder", "SMS"];
pub const SEM_SOM: &str = "nenhum";

/// Som configurado; `None` = sem som.
pub fn som(store: &Store) -> Option<String> {
    match store.config("som_alerta").ok().flatten() {
        Some(s) if s == SEM_SOM => None,
        Some(s) if SONS.contains(&s.as_str()) => Some(s),
        _ => Some(SONS[0].to_string()),
    }
}

/// Mostra um pop-up do Windows com o som escolhido.
pub fn notificar(app: &AppHandle, titulo: &str, corpo: &str, som: Option<&str>) {
    let mut b = app.notification().builder().title(titulo).body(corpo);
    if let Some(s) = som {
        b = b.sound(s);
    }
    let _ = b.show();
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
            let cliente = Cliente::default();
            let mut proxima = Instant::now() + ATRASO_INICIAL;
            loop {
                let pausado = pausado(&store);
                let intervalo = Duration::from_secs(intervalo_min(&store) * 60);
                proxima = proxima.min(Instant::now() + intervalo);
                atualizar(&app, &st, |s| {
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
                rodada(&app, &st, &store, &cliente);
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

fn rodada(app: &AppHandle, st: &Mutex<Status>, store: &Store, cliente: &Cliente) {
    atualizar(app, st, |s| s.rodando = true);
    if store.listar_canais().map(|c| c.is_empty()).unwrap_or(true) {
        atualizar(app, st, |s| {
            s.rodando = false;
            s.resumo = "nenhum canal cadastrado".into();
        });
        return;
    }
    let agora = Utc::now();
    match varrer_telegram(store, cliente, agora, Opcoes::default()) {
        Ok(rel) => {
            let novos: Vec<&Achado> = rel.alertas_novos().collect();
            let som = som(store);
            for (titulo, corpo) in notificacoes(&novos) {
                notificar(app, &titulo, &corpo, som.as_deref());
            }
            if !novos.is_empty() {
                let _ = app.emit("alertas-novos", novos.len());
            }
            crate::dica_bandeja(app, novos.len());
            atualizar(app, st, |s| {
                s.rodando = false;
                s.ultima = Some(agora);
                s.canais_ok = rel.canais_ok.len();
                s.falhas = rel.falhas.clone();
                s.novos_na_ultima = novos.len();
                s.resumo = rel.resumo();
            });
        }
        Err(e) => atualizar(app, st, |s| {
            s.rodando = false;
            s.ultima = Some(agora);
            s.resumo = format!("erro no banco: {e}");
        }),
    }
}

fn cortar(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut c: String = s.chars().take(max - 1).collect();
    c.push('…');
    c
}

/// (título, corpo) de cada notificação. Até [`MAX_NOTIFICACOES`]; passando disso,
/// as primeiras viram notificações e o resto um resumo, para não soterrar a tela.
pub fn notificacoes(novos: &[&Achado]) -> Vec<(String, String)> {
    let individual = |a: &Achado| {
        let d = &a.disparo;
        let preco = d.preco.map(|p| format!("{p} · ")).unwrap_or_default();
        let loja = d.loja.map(|l| format!(" · {}", l.nome())).unwrap_or_default();
        (cortar(&d.titulo, 70), cortar(&format!("{preco}{}{loja}", d.motivo), 180))
    };
    if novos.len() <= MAX_NOTIFICACOES {
        return novos.iter().map(|a| individual(a)).collect();
    }
    let mostrados = MAX_NOTIFICACOES - 1;
    let mut v: Vec<_> = novos[..mostrados].iter().map(|a| individual(a)).collect();
    let resto = &novos[mostrados..];
    let nomes: Vec<String> = resto.iter().take(4).map(|a| cortar(&a.disparo.titulo, 40)).collect();
    v.push((format!("Mais {} alertas novos", resto.len()), cortar(&nomes.join(" · "), 180)));
    v
}

#[cfg(test)]
mod testes {
    use super::*;
    use promo_core::{Centavos, Disparo, Loja};

    fn achado(titulo: &str) -> Achado {
        Achado {
            disparo: Disparo {
                monitor_id: 1,
                chave: format!("produto:{titulo}"),
                preco: Some(Centavos(22990)),
                titulo: titulo.into(),
                motivo: "preço efetivo ≤ R$ 240,00".into(),
                loja: Some(Loja::Amazon),
            },
            link: "https://amzn.to/x".into(),
            origem: "@canal".into(),
            texto: titulo.into(),
            alerta: None,
            repetido: false,
        }
    }

    #[test]
    fn ate_tres_vao_individuais() {
        let a = [achado("Barra Domyos"), achado("Purificador")];
        let refs: Vec<_> = a.iter().collect();
        let n = notificacoes(&refs);
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].0, "Barra Domyos");
        assert_eq!(n[0].1, "R$ 229,90 · preço efetivo ≤ R$ 240,00 · Amazon");
    }

    #[test]
    fn muitos_viram_resumo() {
        let a: Vec<_> = (1..=7).map(|i| achado(&format!("Item {i}"))).collect();
        let refs: Vec<_> = a.iter().collect();
        let n = notificacoes(&refs);
        assert_eq!(n.len(), MAX_NOTIFICACOES);
        assert_eq!(n[2].0, "Mais 5 alertas novos");
        assert_eq!(n[2].1, "Item 3 · Item 4 · Item 5 · Item 6");
    }

    #[test]
    fn nada_novo_nada_de_notificacao() {
        assert!(notificacoes(&[]).is_empty());
    }

    #[test]
    fn corta_texto_longo_sem_quebrar_utf8() {
        let s = "ç".repeat(100);
        let c = cortar(&s, 10);
        assert_eq!(c.chars().count(), 10);
        assert!(c.ends_with('…'));
    }
}
