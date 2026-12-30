//! Comandos chamados pela janela. Tudo que vem dela é validado aqui (fronteira):
//! valores em reais, termos, canais, links.

use crate::Estado;
use crate::atualizacao;
use crate::popup;
use crate::vigia::{self, Ordem, Status};
use chrono::{DateTime, Utc};
use promo_core::{Centavos, Loja, MonitorCfg, Nivel, Termometro, TipoMonitor, termos::CasamentoCfg};
use promo_fontes::Canal;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_opener::OpenerExt;

type R<T> = Result<T, String>;

fn txt(e: impl std::fmt::Display) -> String {
    e.to_string()
}

macro_rules! store {
    ($e:expr) => {
        $e.store.lock().map_err(|_| "banco indisponível".to_string())?
    };
}

// ---------- monitores ----------

/// Formulário como a janela envia: termos em texto livre e valores em reais como texto.
#[derive(Debug, Deserialize)]
pub struct MonitorForm {
    #[serde(default)]
    pub id: i64,
    pub nome: String,
    pub tipo: TipoMonitor,
    pub ativo: bool,
    #[serde(default)]
    pub algum: String,
    #[serde(default)]
    pub todos: String,
    #[serde(default)]
    pub nenhum: String,
    #[serde(default)]
    pub preco_max: String,
    /// Termômetro: os três juntos ou nenhum.
    #[serde(default)]
    pub pelando: String,
    #[serde(default)]
    pub quente: String,
    #[serde(default)]
    pub morno: String,
    pub desconto_min_pct: Option<u8>,
    #[serde(default)]
    pub cupom_min_reais: String,
    pub cupom_min_pct: Option<u8>,
    #[serde(default)]
    pub lojas: Vec<Loja>,
    pub avisar_horario_marcado: bool,
    #[serde(default)]
    pub nota: String,
    #[serde(default = "sim")]
    pub buscar_lojas: bool,
    #[serde(default)]
    pub busca: String,
}

fn sim() -> bool {
    true
}

/// Separa termos por vírgula ou quebra de linha.
fn termos(s: &str) -> Vec<String> {
    s.split([',', '\n']).map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect()
}

fn reais(s: &str, campo: &str) -> R<Option<Centavos>> {
    let limpo = s.trim().trim_start_matches("R$").trim();
    if limpo.is_empty() {
        return Ok(None);
    }
    match Centavos::parse_brl(limpo) {
        Some(c) if c.0 > 0 => Ok(Some(c)),
        _ => Err(format!("{campo}: \"{}\" não é um valor em reais (ex.: 239,90)", s.trim())),
    }
}

fn pct(v: Option<u8>, campo: &str) -> R<Option<u8>> {
    match v {
        Some(p) if !(1..=99).contains(&p) => Err(format!("{campo}: use de 1 a 99%")),
        _ => Ok(v),
    }
}

impl MonitorForm {
    fn termometro(&self) -> R<Option<Termometro>> {
        match (reais(&self.pelando, "Pelando")?, reais(&self.quente, "Quente")?, reais(&self.morno, "Morno")?) {
            (None, None, None) => Ok(None),
            (Some(pelando), Some(quente), Some(morno)) => Ok(Some(Termometro { pelando, quente, morno })),
            _ => Err("Termômetro: preencha pelando, quente e morno, ou deixe os três vazios".into()),
        }
    }

    pub fn para_cfg(self) -> R<MonitorCfg> {
        let termometro = self.termometro()?;
        Ok(MonitorCfg {
            id: self.id,
            nome: self.nome.trim().to_string(),
            tipo: self.tipo,
            ativo: self.ativo,
            casamento: CasamentoCfg {
                algum: termos(&self.algum),
                todos: termos(&self.todos),
                nenhum: termos(&self.nenhum),
            },
            preco_max: reais(&self.preco_max, "Preço normal")?,
            termometro,
            desconto_min_pct: pct(self.desconto_min_pct, "Desconto mínimo")?,
            cupom_min_reais: reais(&self.cupom_min_reais, "Cupom mínimo")?,
            cupom_min_pct: pct(self.cupom_min_pct, "Cupom mínimo em %")?,
            lojas: self.lojas,
            avisar_horario_marcado: self.avisar_horario_marcado,
            nota: self.nota.trim().to_string(),
            buscar_lojas: self.buscar_lojas,
            busca: self.busca.trim().chars().take(100).collect(),
        })
    }
}

#[tauri::command]
pub fn listar_monitores(estado: State<Estado>) -> R<Vec<MonitorCfg>> {
    store!(estado).listar_monitores().map_err(txt)
}

#[tauri::command]
pub fn salvar_monitor(estado: State<Estado>, form: MonitorForm) -> R<i64> {
    let cfg = form.para_cfg()?;
    store!(estado).salvar_monitor(&cfg, Utc::now()).map_err(txt)
}

#[tauri::command]
pub fn ativar_monitor(estado: State<Estado>, id: i64, ativo: bool) -> R<()> {
    let s = store!(estado);
    let mut cfg = s
        .listar_monitores()
        .map_err(txt)?
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("monitor #{id} não existe"))?;
    cfg.ativo = ativo;
    s.salvar_monitor(&cfg, Utc::now()).map(|_| ()).map_err(txt)
}

#[tauri::command]
pub fn remover_monitor(estado: State<Estado>, id: i64) -> R<bool> {
    store!(estado).remover_monitor(id).map_err(txt)
}

#[derive(Serialize)]
pub struct LojaView {
    slug: &'static str,
    nome: &'static str,
}

#[tauri::command]
pub fn lojas() -> Vec<LojaView> {
    Loja::TODAS.iter().map(|l| LojaView { slug: l.slug(), nome: l.nome() }).collect()
}

// ---------- pesquisa de preço com IA ----------

#[derive(Serialize)]
pub struct PesquisaView {
    id: i64,
    monitor_id: Option<i64>,
    #[serde(flatten)]
    pesquisa: promo_core::PesquisaPreco,
    custo_usd: Option<f64>,
    aplicada: bool,
    criado_em: DateTime<Utc>,
}

impl From<promo_store::PesquisaSalva> for PesquisaView {
    fn from(p: promo_store::PesquisaSalva) -> Self {
        PesquisaView {
            id: p.id,
            monitor_id: p.monitor_id,
            pesquisa: p.pesquisa,
            custo_usd: p.custo_usd,
            aplicada: p.aplicada,
            criado_em: p.criado_em,
        }
    }
}

/// Roda o Claude Code fora da thread da janela (leva minutos) e grava a pesquisa.
/// Não mexe no monitor: quem decide usar os preços é o usuário.
#[tauri::command]
pub async fn pesquisar_preco(
    app: AppHandle,
    produto: String,
    detalhes: String,
    monitor_id: Option<i64>,
) -> R<PesquisaView> {
    use tauri::Manager;
    let modelo = {
        let estado = app.state::<Estado>();
        let s = store!(estado);
        if !ia_ativa(&s) {
            return Err("A pesquisa com IA está desligada: precisa da assinatura do Claude, conecte em Ajustes.".into());
        }
        if let Some(id) = monitor_id.filter(|id| *id > 0) {
            s.monitor(id).map_err(txt)?;
        }
        s.config("ia_modelo").map_err(txt)?
    };
    let r = tauri::async_runtime::spawn_blocking(move || {
        let exec = promo_ia::ClaudeCli::novo(modelo)?;
        promo_ia::pesquisar_preco(&exec, &produto, &detalhes)
    })
    .await
    .map_err(txt)?
    .map_err(txt)?;
    let estado = app.state::<Estado>();
    let s = store!(estado);
    let id = s.registrar_pesquisa(&r.pesquisa, monitor_id.filter(|id| *id > 0), r.custo_usd, Utc::now()).map_err(txt)?;
    let salva = s.pesquisas(None, 1).map_err(txt)?.into_iter().find(|p| p.id == id);
    salva.map(PesquisaView::from).ok_or_else(|| "pesquisa gravada mas não relida".into())
}

fn ia_ativa(s: &promo_store::Store) -> bool {
    s.config("ia_ativa").ok().flatten().as_deref() == Some("1")
}

#[derive(Serialize)]
pub struct IaView {
    #[serde(flatten)]
    claude: promo_ia::StatusClaude,
    ativa: bool,
}

/// Situação da conexão com o Claude. Consulta `claude auth status` (não gasta uso).
#[tauri::command]
pub async fn ia_status(app: AppHandle) -> R<IaView> {
    use tauri::Manager;
    let claude = tauri::async_runtime::spawn_blocking(promo_ia::status_claude).await.map_err(txt)?;
    let estado = app.state::<Estado>();
    let s = store!(estado);
    let mut ativa = ia_ativa(&s);
    // Ligada mas sem login (ex.: logout feito no terminal): desliga para não prometer o que não roda.
    if ativa && claude.instalado && !claude.logado && claude.erro.is_none() {
        s.definir_config("ia_ativa", "0").map_err(txt)?;
        ativa = false;
    }
    Ok(IaView { claude, ativa })
}

/// Abre o login do Claude Code numa janela própria; o app não vê nem guarda credenciais.
#[tauri::command]
pub fn ia_conectar() -> R<()> {
    promo_ia::abrir_login().map_err(txt)
}

/// Liga só com login feito; desligar não desloga o Claude Code (que é do usuário).
#[tauri::command]
pub async fn ia_definir_ativa(app: AppHandle, ativa: bool) -> R<bool> {
    use tauri::Manager;
    if ativa {
        let st = tauri::async_runtime::spawn_blocking(promo_ia::status_claude).await.map_err(txt)?;
        if !st.instalado {
            return Err("Claude Code não encontrado neste computador.".into());
        }
        if !st.logado {
            return Err("Faça o login do Claude primeiro (botão Conectar).".into());
        }
    }
    let estado = app.state::<Estado>();
    store!(estado).definir_config("ia_ativa", if ativa { "1" } else { "0" }).map_err(txt)?;
    Ok(ativa)
}

#[tauri::command]
pub fn aplicar_pesquisa(estado: State<Estado>, pesquisa_id: i64, monitor_id: i64) -> R<()> {
    store!(estado).aplicar_pesquisa(pesquisa_id, monitor_id, Utc::now()).map(|_| ()).map_err(txt)
}

#[tauri::command]
pub fn pesquisas(estado: State<Estado>, monitor_id: Option<i64>) -> R<Vec<PesquisaView>> {
    Ok(store!(estado).pesquisas(monitor_id, 200).map_err(txt)?.into_iter().map(PesquisaView::from).collect())
}

// ---------- canais ----------

#[derive(Serialize)]
pub struct CanalView {
    nome: String,
    ativo: bool,
    ultimo_post: Option<i64>,
    ultima_leitura: Option<DateTime<Utc>>,
    ultimo_erro: Option<String>,
    descanso_ate: Option<DateTime<Utc>>,
}

#[tauri::command]
pub fn listar_canais(estado: State<Estado>) -> R<Vec<CanalView>> {
    Ok(store!(estado)
        .listar_canais()
        .map_err(txt)?
        .into_iter()
        .map(|c| CanalView {
            nome: c.nome,
            ativo: c.ativo,
            ultimo_post: c.ultimo_post,
            ultima_leitura: c.ultima_leitura,
            ultimo_erro: c.ultimo_erro,
            descanso_ate: c.descanso_ate,
        })
        .collect())
}

#[tauri::command]
pub fn adicionar_canal(estado: State<Estado>, nome: String) -> R<String> {
    let canal = Canal::parse(&nome).map_err(txt)?;
    store!(estado).adicionar_canal(canal.nome()).map_err(txt)?;
    Ok(canal.nome().to_string())
}

#[tauri::command]
pub fn ativar_canal(estado: State<Estado>, nome: String, ativo: bool) -> R<bool> {
    store!(estado).ativar_canal(&nome, ativo).map_err(txt)
}

#[tauri::command]
pub fn remover_canal(estado: State<Estado>, nome: String) -> R<bool> {
    store!(estado).remover_canal(&nome).map_err(txt)
}

// ---------- alertas ----------

#[derive(Serialize)]
pub struct AlertaView {
    id: i64,
    monitor_id: i64,
    titulo: String,
    preco: Option<Centavos>,
    nivel: Option<Nivel>,
    motivo: String,
    loja: Option<String>,
    link: String,
    origem: String,
    texto: String,
    criado_em: DateTime<Utc>,
    visto: bool,
    condicoes: Vec<String>,
    publicado_em: Option<DateTime<Utc>>,
    /// Publicado bem antes de ser lido: veio do período em que o app esteve fechado.
    recuperado: bool,
}

#[tauri::command]
pub fn alertas(estado: State<Estado>, limite: Option<usize>) -> R<Vec<AlertaView>> {
    Ok(store!(estado)
        .alertas_recentes(limite.unwrap_or(100).min(500))
        .map_err(txt)?
        .into_iter()
        .map(|a| AlertaView {
            id: a.id,
            monitor_id: a.monitor_id,
            titulo: a.titulo,
            preco: a.preco,
            nivel: a.nivel,
            motivo: a.motivo,
            loja: a.loja.map(|s| Loja::de_slug(&s).map_or(s, |l| l.nome().to_string())),
            link: a.link,
            origem: a.origem,
            texto: a.texto,
            recuperado: a.publicado_em.is_some_and(|p| a.criado_em - p > promo_motor::ATRASO_RECUPERADO),
            criado_em: a.criado_em,
            visto: a.visto,
            condicoes: a.condicoes,
            publicado_em: a.publicado_em,
        })
        .collect())
}

#[tauri::command]
pub fn marcar_vistos(app: AppHandle, estado: State<Estado>) -> R<usize> {
    let n = store!(estado).marcar_vistos().map_err(txt)?;
    crate::contador::mostrar(&app, 0);
    let _ = app.emit("alertas-lidos", ());
    Ok(n)
}

/// Item do histórico de preços de um monitor: um alerta com preço registrado.
#[derive(Serialize)]
pub struct HistoricoPrecoView {
    preco: Centavos,
    nivel: Option<Nivel>,
    titulo: String,
    criado_em: DateTime<Utc>,
}

/// Alertas com preço de um monitor em ordem cronológica.
/// Deixa claro na UI que são preços de alertas, não do mercado inteiro.
#[tauri::command]
pub fn historico_precos(estado: State<Estado>, monitor_id: i64) -> R<Vec<HistoricoPrecoView>> {
    Ok(store!(estado)
        .historico_precos(monitor_id, 500)
        .map_err(txt)?
        .into_iter()
        .map(|i| HistoricoPrecoView { preco: i.preco, nivel: i.nivel, titulo: i.titulo, criado_em: i.criado_em })
        .collect())
}

/// Marca um alerta como lido (ao abrir a oferta, na janela ou no pop-up).
#[tauri::command]
pub fn marcar_visto(app: AppHandle, estado: State<Estado>, id: i64) -> R<()> {
    let restantes = {
        let s = store!(estado);
        s.marcar_visto(id).map_err(txt)?;
        s.nao_vistos().map_err(txt)?
    };
    crate::contador::mostrar(&app, restantes);
    let _ = app.emit("alertas-lidos", ());
    Ok(())
}

/// Só abre http(s) no navegador padrão; nada de `file:` ou esquemas de app.
pub fn link_seguro(url: &str) -> R<&str> {
    let u = url.trim();
    let ok = (u.starts_with("https://") || u.starts_with("http://")) && !u.chars().any(char::is_whitespace);
    if ok { Ok(u) } else { Err(format!("link recusado: {u}")) }
}

#[tauri::command]
pub fn abrir_link(app: AppHandle, url: String) -> R<()> {
    let u = link_seguro(&url)?;
    app.opener().open_url(u, None::<&str>).map_err(txt)
}

// ---------- vigia e ajustes ----------

#[derive(Serialize)]
pub struct StatusView {
    #[serde(flatten)]
    vigia: Status,
    iniciar_com_windows: bool,
    banco: String,
    som: String,
}

#[tauri::command]
pub fn status(app: AppHandle, estado: State<Estado>) -> StatusView {
    StatusView {
        vigia: estado.vigia.status(),
        iniciar_com_windows: app.autolaunch().is_enabled().unwrap_or(false),
        banco: estado.banco.display().to_string(),
        som: estado
            .store
            .lock()
            .ok()
            .and_then(|s| vigia::som(&s))
            .unwrap_or_else(|| popup::SEM_SOM.to_string()),
    }
}

#[tauri::command]
pub fn definir_busca_lojas(estado: State<Estado>, ligada: bool, intervalo_min: u64) -> R<()> {
    if !(vigia::BUSCA_INTERVALO_MIN..=vigia::BUSCA_INTERVALO_MAX).contains(&intervalo_min) {
        return Err(format!(
            "intervalo da busca: use de {} a {} minutos",
            vigia::BUSCA_INTERVALO_MIN,
            vigia::BUSCA_INTERVALO_MAX
        ));
    }
    let s = store!(estado);
    s.definir_config("busca_lojas", if ligada { "1" } else { "0" }).map_err(txt)?;
    s.definir_config("busca_intervalo_min", &intervalo_min.to_string()).map_err(txt)?;
    estado.vigia.enviar(Ordem::Recarregar);
    Ok(())
}

/// Termo buscado nas lojas por monitor (só os que buscam).
#[tauri::command]
pub fn buscas_dos_monitores(estado: State<Estado>) -> R<Vec<(i64, String)>> {
    Ok(store!(estado)
        .listar_monitores()
        .map_err(txt)?
        .into_iter()
        .filter_map(|m| m.termo_de_busca().map(|t| (m.id, t)))
        .collect())
}

/// Texto que será buscado nas lojas para este formulário (para mostrar na janela).
#[tauri::command]
pub fn previa_busca(form: MonitorForm) -> Option<String> {
    form.para_cfg().ok()?.termo_de_busca()
}

#[tauri::command]
pub fn definir_som(estado: State<Estado>, som: String) -> R<()> {
    if som != popup::SEM_SOM && !popup::SONS.iter().any(|(n, _)| *n == som) {
        return Err(format!("som desconhecido: {som}"));
    }
    store!(estado).definir_config("som_alerta", &som).map_err(txt)
}

/// Mostra um alerta de exemplo no pop-up, com o som atual. Assíncrono: criar janela
/// dentro de comando síncrono trava no Windows.
#[tauri::command]
pub async fn testar_alerta(app: AppHandle, estado: State<'_, Estado>) -> R<()> {
    let som = vigia::som(&*store!(estado));
    popup::mostrar(
        &app,
        vec![popup::ItemPopup {
            id: None,
            titulo: "Alerta de teste: é assim que um alerta aparece".into(),
            preco: Some("R$ 229,90".into()),
            nivel: Some(Nivel::Pelando),
            detalhe: "23% abaixo do normal (R$ 299,90) · Amazon".into(),
            link: String::new(),
            condicoes: vec!["cupom BARRA10: 10% OFF · limite R$ 30,00".into(), "só no app".into()],
            aviso: None,
        }],
    );
    if let Some(s) = som {
        popup::tocar(&s);
    }
    Ok(())
}

/// O que o pop-up deve mostrar agora (a página pede ao abrir).
#[tauri::command]
pub fn conteudo_popup(fila: State<popup::FilaPopup>) -> popup::ConteudoPopup {
    fila.0.lock().map(|c| c.clone()).unwrap_or_default()
}

/// A página do pop-up mediu a própria altura: ajusta, põe no canto e mostra.
#[tauri::command]
pub fn posicionar_popup(app: AppHandle, altura: f64) -> R<()> {
    popup::posicionar(&app, altura).map_err(txt)
}

#[tauri::command]
pub fn fechar_popup(app: AppHandle) {
    popup::fechar(&app);
}

/// Traz a janela principal (o pop-up chama ao clicar em "ver todos").
#[tauri::command]
pub fn mostrar_janela(app: AppHandle) {
    crate::mostrar(&app);
}

#[tauri::command]
pub fn escanear_agora(estado: State<Estado>) {
    estado.vigia.enviar(Ordem::Agora);
}

#[tauri::command]
pub fn definir_pausa(app: AppHandle, estado: State<Estado>, pausado: bool) -> R<()> {
    store!(estado).definir_config("pausado", if pausado { "1" } else { "0" }).map_err(txt)?;
    crate::sincronizar_pausa(&app, pausado);
    estado.vigia.enviar(Ordem::Recarregar);
    Ok(())
}

#[tauri::command]
pub fn definir_intervalo(estado: State<Estado>, minutos: u64) -> R<u64> {
    if !(vigia::INTERVALO_MIN..=vigia::INTERVALO_MAX).contains(&minutos) {
        return Err(format!("intervalo: use de {} a {} minutos", vigia::INTERVALO_MIN, vigia::INTERVALO_MAX));
    }
    store!(estado).definir_config("intervalo_min", &minutos.to_string()).map_err(txt)?;
    estado.vigia.enviar(Ordem::Recarregar);
    Ok(minutos)
}

#[tauri::command]
pub fn definir_inicio_windows(app: AppHandle, ligado: bool) -> R<bool> {
    let al = app.autolaunch();
    if ligado { al.enable() } else { al.disable() }.map_err(txt)?;
    al.is_enabled().map_err(txt)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn form() -> MonitorForm {
        MonitorForm {
            id: 0,
            nome: "  Barra de porta ".into(),
            tipo: TipoMonitor::Produto,
            ativo: true,
            algum: "domyos, barra fixa\n".into(),
            todos: "barra".into(),
            nenhum: "usad,, recondicionad".into(),
            preco_max: "R$ 239,90".into(),
            pelando: String::new(),
            quente: String::new(),
            morno: String::new(),
            desconto_min_pct: None,
            cupom_min_reais: String::new(),
            cupom_min_pct: None,
            lojas: vec![Loja::Amazon],
            avisar_horario_marcado: true,
            nota: String::new(),
            buscar_lojas: true,
            busca: String::new(),
        }
    }

    #[test]
    fn formulario_vira_cfg() {
        let cfg = form().para_cfg().unwrap();
        assert_eq!(cfg.nome, "Barra de porta");
        assert_eq!(cfg.casamento.algum, ["domyos", "barra fixa"]);
        assert_eq!(cfg.casamento.nenhum, ["usad", "recondicionad"]);
        assert_eq!(cfg.preco_max, Some(Centavos(23990)));
        assert_eq!(cfg.cupom_min_reais, None);
        assert!(promo_core::Monitor::novo(cfg).is_ok());
    }

    #[test]
    fn termometro_do_formulario() {
        let com = |p: &str, q: &str, m: &str| MonitorForm { pelando: p.into(), quente: q.into(), morno: m.into(), ..form() }.para_cfg();
        assert_eq!(com("", " ", "").unwrap().termometro, None);
        let t = com("180", "200,00", "R$ 220").unwrap().termometro.unwrap();
        assert_eq!((t.pelando, t.quente, t.morno), (Centavos(18000), Centavos(20000), Centavos(22000)));
        assert!(com("180", "", "220").unwrap_err().contains("os três"));
    }

    #[test]
    fn recusa_valores_invalidos_na_fronteira() {
        let mut f = form();
        f.preco_max = "barato".into();
        assert!(f.para_cfg().unwrap_err().contains("Preço normal"));
        let mut f = form();
        f.preco_max = "0".into();
        assert!(f.para_cfg().is_err());
        let mut f = form();
        f.desconto_min_pct = Some(120);
        assert!(f.para_cfg().unwrap_err().contains("1 a 99"));
    }

    #[test]
    fn formulario_aceita_json_da_janela() {
        let json = r#"{"nome":"Cupons ML","tipo":"cupom","ativo":true,"cupom_min_reais":"100",
            "cupom_min_pct":15,"desconto_min_pct":null,"lojas":["mercadolivre"],"avisar_horario_marcado":false}"#;
        let cfg = serde_json::from_str::<MonitorForm>(json).unwrap().para_cfg().unwrap();
        assert_eq!(cfg.tipo, TipoMonitor::Cupom);
        assert_eq!(cfg.lojas, [Loja::MercadoLivre]);
        assert_eq!(cfg.cupom_min_reais, Some(Centavos::de_reais(100)));
    }

    #[test]
    fn so_abre_http() {
        assert!(link_seguro("https://amzn.to/abc").is_ok());
        assert!(link_seguro("file:///C:/Windows/system32/calc.exe").is_err());
        assert!(link_seguro("javascript:alert(1)").is_err());
        assert!(link_seguro("https://x.com/a b").is_err());
    }
}

// ---------- Discord ----------

#[derive(Serialize)]
pub struct DiscordStatus {
    ativo: bool,
    configurado: bool,
}

/// Situação do webhook: se está ativo e se tem URL configurada.
/// A URL nunca é devolvida.
#[tauri::command]
pub fn discord_status(estado: State<Estado>) -> R<DiscordStatus> {
    let s = store!(estado);
    Ok(DiscordStatus {
        ativo: crate::discord::ativo(&s),
        configurado: crate::discord::webhook_url(&s).is_some(),
    })
}

/// Valida e salva a URL do webhook. String vazia remove a URL e desativa.
/// A URL não aparece em nenhuma mensagem de erro devolvida.
#[tauri::command]
pub fn discord_salvar_webhook(estado: State<Estado>, url: String) -> R<()> {
    let s = store!(estado);
    let url = url.trim().to_string();
    if url.is_empty() {
        // Remover: sobrescreve com valor sentinela vazio; alternativa seria deletar a chave
        // mas o store só tem definir_config. Desativa junto.
        s.definir_config(crate::discord::CHAVE_WEBHOOK, "").map_err(txt)?;
        s.definir_config(crate::discord::CHAVE_ATIVO, "0").map_err(txt)?;
        return Ok(());
    }
    // Valida sem expor a URL no erro
    crate::discord::validar_url(&url)?;
    s.definir_config(crate::discord::CHAVE_WEBHOOK, &url).map_err(txt)?;
    Ok(())
}

/// Liga ou desliga o envio para o Discord. Só liga se já houver URL configurada.
#[tauri::command]
pub fn discord_definir_ativo(estado: State<Estado>, ativo: bool) -> R<bool> {
    let s = store!(estado);
    if ativo {
        let url = crate::discord::webhook_url(&s);
        let configurado = url.map(|u| !u.is_empty()).unwrap_or(false);
        if !configurado {
            return Err("configure o webhook do Discord antes de ativar".into());
        }
    }
    s.definir_config(crate::discord::CHAVE_ATIVO, if ativo { "1" } else { "0" }).map_err(txt)?;
    Ok(ativo)
}

/// Envia uma mensagem de teste; falha genérica sem expor a URL.
#[tauri::command]
pub async fn discord_testar(estado: State<'_, Estado>) -> R<()> {
    let url = {
        let s = store!(estado);
        if !crate::discord::ativo(&s) {
            return Err("o webhook do Discord não está ativo".into());
        }
        let u = crate::discord::webhook_url(&s).unwrap_or_default();
        if u.is_empty() {
            return Err("webhook não configurado".into());
        }
        u
    };
    tauri::async_runtime::spawn_blocking(move || crate::discord::enviar_teste(&url))
        .await
        .map_err(txt)?
        .map_err(|()| "falha ao enviar a mensagem de teste (verifique a URL e a conexão)".to_string())
}

// ---------- atualização ----------

#[tauri::command]
pub fn atualizacao_status(app: AppHandle) -> atualizacao::AtualizacaoView {
    atualizacao::view(&app)
}

#[tauri::command]
pub async fn verificar_atualizacao(app: AppHandle) -> R<atualizacao::AtualizacaoView> {
    atualizacao::verificar(&app).await
}

#[tauri::command]
pub async fn instalar_atualizacao(app: AppHandle) -> R<()> {
    atualizacao::instalar(&app).await
}
