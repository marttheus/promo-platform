//! Banco local (SQLite): monitores, canais com cursor, alertas com dedupe.
//! Tudo que entra passa pela validação do domínio; o que sai já é tipo válido.

use chrono::{DateTime, Duration, Utc};
use promo_core::cupom::DetalheCodigo;
use promo_core::{Centavos, Disparo, Monitor, MonitorCfg, Nivel, PesquisaPreco, TipoMonitor, monitor::ErroMonitor};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// Cupom igual dentro desta janela não alerta de novo.
pub const JANELA_CUPOM: Duration = Duration::days(7);
/// Produto: dentro desta janela só realerta se o preço cair.
pub const JANELA_PRODUTO: Duration = Duration::days(30);

#[derive(Debug, thiserror::Error)]
pub enum ErroStore {
    #[error("banco: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("monitor inválido: {0}")]
    Monitor(#[from] ErroMonitor),
    #[error("monitor #{id} gravado com JSON inválido: {erro}")]
    MonitorCorrompido { id: i64, erro: String },
    #[error("monitor #{0} não existe")]
    MonitorInexistente(i64),
    #[error("pesquisa #{0} não existe")]
    PesquisaInexistente(i64),
    #[error("pesquisa #{id} gravada com JSON inválido: {erro}")]
    PesquisaCorrompida { id: i64, erro: String },
    #[error("pesquisa de preço só se aplica a monitor de produto")]
    PesquisaEmMonitorDeCupom,
}

pub type Resultado<T> = Result<T, ErroStore>;

const MIGRACOES: &[&str] = &[r#"
    CREATE TABLE monitores (
        id            INTEGER PRIMARY KEY,
        cfg           TEXT NOT NULL,
        criado_em     TEXT NOT NULL,
        atualizado_em TEXT NOT NULL
    );
    CREATE TABLE canais (
        nome           TEXT PRIMARY KEY COLLATE NOCASE,
        ativo          INTEGER NOT NULL DEFAULT 1,
        ultimo_post    INTEGER,
        ultima_leitura TEXT,
        ultimo_erro    TEXT,
        descanso_ate   TEXT
    );
    CREATE TABLE alertas (
        id         INTEGER PRIMARY KEY,
        monitor_id INTEGER NOT NULL,
        chave      TEXT NOT NULL,
        preco      INTEGER,
        titulo     TEXT NOT NULL,
        motivo     TEXT NOT NULL,
        loja       TEXT,
        link       TEXT NOT NULL,
        origem     TEXT NOT NULL,
        texto      TEXT NOT NULL,
        criado_em  TEXT NOT NULL,
        visto      INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX alertas_dedupe ON alertas(monitor_id, chave, criado_em);
    CREATE TABLE config (chave TEXT PRIMARY KEY, valor TEXT NOT NULL);
"#, r#"
    CREATE TABLE pesquisas_preco (
        id         INTEGER PRIMARY KEY,
        monitor_id INTEGER REFERENCES monitores(id) ON DELETE SET NULL,
        produto    TEXT NOT NULL,
        preco_alvo INTEGER NOT NULL,
        dados      TEXT NOT NULL,
        custo_usd  REAL,
        aplicada   INTEGER NOT NULL DEFAULT 0,
        criado_em  TEXT NOT NULL
    );
    CREATE INDEX pesquisas_monitor ON pesquisas_preco(monitor_id, criado_em);
"#, r#"
    ALTER TABLE alertas ADD COLUMN condicoes TEXT NOT NULL DEFAULT '[]';
    ALTER TABLE alertas ADD COLUMN publicado_em TEXT;
    CREATE TABLE cupons (
        codigo           TEXT PRIMARY KEY,
        loja             TEXT,
        detalhe          TEXT NOT NULL,
        conferido_em     TEXT,
        conferido_origem TEXT,
        primeiro_visto   TEXT NOT NULL,
        ultimo_visto     TEXT NOT NULL
    );
    CREATE TABLE cupom_ofertas (
        codigo   TEXT NOT NULL REFERENCES cupons(codigo) ON DELETE CASCADE,
        oferta   TEXT NOT NULL,
        titulo   TEXT NOT NULL,
        link     TEXT NOT NULL,
        visto_em TEXT NOT NULL,
        PRIMARY KEY (codigo, oferta)
    );
    CREATE INDEX cupons_visto ON cupons(ultimo_visto);
"#, r#"
    ALTER TABLE alertas ADD COLUMN nivel TEXT;
"#];

/// Cupom que já apareceu em algum post: o que se sabe dele e em quais ofertas foi citado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CupomConhecido {
    pub codigo: String,
    pub loja: Option<String>,
    /// Valor e condições. Só tem valor se algum post do próprio cupom trouxe.
    pub detalhe: DetalheCodigo,
    /// Quando e onde um post do próprio cupom trouxe valor e condições.
    pub conferido_em: Option<DateTime<Utc>>,
    pub conferido_origem: Option<String>,
    pub ofertas: Vec<OfertaComCupom>,
    pub primeiro_visto: DateTime<Utc>,
    pub ultimo_visto: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfertaComCupom {
    pub titulo: String,
    pub link: String,
    pub visto_em: DateTime<Utc>,
}

pub struct Store {
    con: Connection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanalInfo {
    pub nome: String,
    pub ativo: bool,
    pub ultimo_post: Option<i64>,
    pub ultima_leitura: Option<DateTime<Utc>>,
    pub ultimo_erro: Option<String>,
    pub descanso_ate: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alerta {
    pub id: i64,
    pub monitor_id: i64,
    pub chave: String,
    pub preco: Option<Centavos>,
    /// Termômetro na hora do alerta; `None` em cupom ou monitor sem termômetro.
    pub nivel: Option<Nivel>,
    pub titulo: String,
    pub motivo: String,
    pub loja: Option<String>,
    pub link: String,
    pub origem: String,
    pub texto: String,
    pub criado_em: DateTime<Utc>,
    pub visto: bool,
    pub condicoes: Vec<String>,
    /// Quando a oferta foi publicada na fonte (se a fonte diz). Bem antes de `criado_em`
    /// = alerta recuperado do período em que o app esteve fechado.
    pub publicado_em: Option<DateTime<Utc>>,
}

/// Entrada do histórico de preços de um monitor: um alerta que tinha preço.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricoPrecoItem {
    pub preco: Centavos,
    pub nivel: Option<Nivel>,
    pub titulo: String,
    pub criado_em: DateTime<Utc>,
}

/// Pesquisa de preço gravada, com de onde veio e se já foi aplicada.
#[derive(Debug, Clone, PartialEq)]
pub struct PesquisaSalva {
    pub id: i64,
    pub monitor_id: Option<i64>,
    pub pesquisa: PesquisaPreco,
    pub custo_usd: Option<f64>,
    pub aplicada: bool,
    pub criado_em: DateTime<Utc>,
}

/// O que acompanha um disparo ao ser gravado.
#[derive(Debug, Clone)]
pub struct Contexto<'a> {
    pub link: &'a str,
    pub origem: &'a str,
    pub texto: &'a str,
    pub agora: DateTime<Utc>,
    pub publicado_em: Option<DateTime<Utc>>,
}

fn ts(d: DateTime<Utc>) -> String {
    d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn ler_ts(s: Option<String>) -> Option<DateTime<Utc>> {
    s.and_then(|s| DateTime::parse_from_rfc3339(&s).ok()).map(|d| d.with_timezone(&Utc))
}

/// Onde o app e a CLI guardam o banco: `PROMO_DB` ou `%APPDATA%\promo-platform\promo.db`.
pub fn caminho_padrao() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("PROMO_DB") {
        return p.into();
    }
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_else(|| ".".into());
    base.join("promo-platform").join("promo.db")
}

/// Canais públicos que o bot antigo lia (canais_publicos.txt): ponto de partida do primeiro uso.
pub const CANAIS_INICIAIS: [&str; 10] = [
    "focandoeletro",
    "ofertasthautec",
    "xetdaspromocoes",
    "urubupromo",
    "promo_imperdivel",
    "escolhasegura",
    "EconoMister",
    "pelandobr",
    "pechinchou",
    "cuponomia",
];

impl Store {
    pub fn abrir(caminho: &Path) -> Resultado<Self> {
        if let Some(dir) = caminho.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        Self::iniciar(Connection::open(caminho)?)
    }

    pub fn em_memoria() -> Resultado<Self> {
        Self::iniciar(Connection::open_in_memory()?)
    }

    fn iniciar(con: Connection) -> Resultado<Self> {
        con.busy_timeout(std::time::Duration::from_secs(5))?;
        con.pragma_update(None, "journal_mode", "WAL")?;
        con.pragma_update(None, "foreign_keys", true)?;
        let versao: i64 = con.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRACOES.iter().enumerate().skip(versao.max(0) as usize) {
            con.execute_batch(&format!("BEGIN; {sql}; PRAGMA user_version = {}; COMMIT;", i + 1))?;
        }
        Ok(Store { con })
    }

    // ---------- monitores ----------

    /// Valida e grava. `cfg.id == 0` cria; senão atualiza. Devolve o id.
    pub fn salvar_monitor(&self, cfg: &MonitorCfg, agora: DateTime<Utc>) -> Resultado<i64> {
        Monitor::novo(cfg.clone())?;
        let json = serde_json::to_string(cfg).expect("MonitorCfg serializa");
        if cfg.id == 0 {
            self.con.execute(
                "INSERT INTO monitores (cfg, criado_em, atualizado_em) VALUES (?1, ?2, ?2)",
                params![json, ts(agora)],
            )?;
            let id = self.con.last_insert_rowid();
            let mut com_id = cfg.clone();
            com_id.id = id;
            self.con.execute(
                "UPDATE monitores SET cfg = ?1 WHERE id = ?2",
                params![serde_json::to_string(&com_id).expect("serializa"), id],
            )?;
            Ok(id)
        } else {
            let n = self.con.execute(
                "UPDATE monitores SET cfg = ?1, atualizado_em = ?2 WHERE id = ?3",
                params![json, ts(agora), cfg.id],
            )?;
            if n == 0 {
                return Err(ErroStore::MonitorInexistente(cfg.id));
            }
            Ok(cfg.id)
        }
    }

    pub fn listar_monitores(&self) -> Resultado<Vec<MonitorCfg>> {
        let mut st = self.con.prepare("SELECT id, cfg FROM monitores ORDER BY id")?;
        let linhas = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for l in linhas {
            let (id, json) = l?;
            let mut cfg: MonitorCfg =
                serde_json::from_str(&json).map_err(|e| ErroStore::MonitorCorrompido { id, erro: e.to_string() })?;
            cfg.id = id;
            out.push(cfg);
        }
        Ok(out)
    }

    pub fn monitores_ativos(&self) -> Resultado<Vec<Monitor>> {
        self.listar_monitores()?
            .into_iter()
            .filter(|c| c.ativo)
            .map(|c| Monitor::novo(c).map_err(ErroStore::from))
            .collect()
    }

    pub fn remover_monitor(&self, id: i64) -> Resultado<bool> {
        Ok(self.con.execute("DELETE FROM monitores WHERE id = ?1", [id])? > 0)
    }

    pub fn monitor(&self, id: i64) -> Resultado<MonitorCfg> {
        self.listar_monitores()?.into_iter().find(|m| m.id == id).ok_or(ErroStore::MonitorInexistente(id))
    }

    // ---------- pesquisas de preço ----------

    /// Grava uma pesquisa já validada (o registro das fontes). Devolve o id.
    pub fn registrar_pesquisa(
        &self,
        p: &PesquisaPreco,
        monitor_id: Option<i64>,
        custo_usd: Option<f64>,
        agora: DateTime<Utc>,
    ) -> Resultado<i64> {
        if let Some(id) = monitor_id {
            self.monitor(id)?;
        }
        self.con.execute(
            "INSERT INTO pesquisas_preco (monitor_id, produto, preco_alvo, dados, custo_usd, criado_em)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                monitor_id,
                p.produto,
                p.preco_max.0,
                serde_json::to_string(p).expect("PesquisaPreco serializa"),
                custo_usd,
                ts(agora)
            ],
        )?;
        Ok(self.con.last_insert_rowid())
    }

    /// Mais recentes primeiro; `monitor_id` filtra as de um monitor.
    pub fn pesquisas(&self, monitor_id: Option<i64>, limite: usize) -> Resultado<Vec<PesquisaSalva>> {
        let mut st = self.con.prepare(
            "SELECT id, monitor_id, dados, custo_usd, aplicada, criado_em FROM pesquisas_preco
             WHERE ?1 IS NULL OR monitor_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let linhas = st.query_map(params![monitor_id, limite as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<f64>>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for l in linhas {
            let (id, monitor_id, dados, custo_usd, aplicada, criado) = l?;
            let pesquisa = serde_json::from_str(&dados)
                .map_err(|e| ErroStore::PesquisaCorrompida { id, erro: e.to_string() })?;
            let criado_em = ler_ts(Some(criado)).unwrap_or_default();
            out.push(PesquisaSalva { id, monitor_id, pesquisa, custo_usd, aplicada, criado_em });
        }
        Ok(out)
    }

    /// Usa o preço normal e o termômetro da pesquisa no monitor e liga os dois.
    pub fn aplicar_pesquisa(&self, pesquisa_id: i64, monitor_id: i64, agora: DateTime<Utc>) -> Resultado<MonitorCfg> {
        let dados: Option<String> = self
            .con
            .query_row("SELECT dados FROM pesquisas_preco WHERE id = ?1", [pesquisa_id], |r| r.get(0))
            .optional()?;
        let p: PesquisaPreco = serde_json::from_str(&dados.ok_or(ErroStore::PesquisaInexistente(pesquisa_id))?)
            .map_err(|e| ErroStore::PesquisaCorrompida { id: pesquisa_id, erro: e.to_string() })?;
        let mut cfg = self.monitor(monitor_id)?;
        if cfg.tipo != TipoMonitor::Produto {
            return Err(ErroStore::PesquisaEmMonitorDeCupom);
        }
        cfg.preco_max = Some(p.preco_max);
        cfg.termometro = p.termometro;
        self.salvar_monitor(&cfg, agora)?;
        self.con.execute(
            "UPDATE pesquisas_preco SET aplicada = 1, monitor_id = ?1 WHERE id = ?2",
            params![monitor_id, pesquisa_id],
        )?;
        Ok(cfg)
    }

    // ---------- canais ----------

    /// Adiciona (ou reativa) um canal. Devolve `true` se era novo.
    pub fn adicionar_canal(&self, nome: &str) -> Resultado<bool> {
        let n = self.con.execute("INSERT OR IGNORE INTO canais (nome) VALUES (?1)", [nome])?;
        if n == 0 {
            self.con.execute("UPDATE canais SET ativo = 1 WHERE nome = ?1", [nome])?;
        }
        Ok(n > 0)
    }

    pub fn remover_canal(&self, nome: &str) -> Resultado<bool> {
        Ok(self.con.execute("DELETE FROM canais WHERE nome = ?1", [nome])? > 0)
    }

    pub fn ativar_canal(&self, nome: &str, ativo: bool) -> Resultado<bool> {
        Ok(self.con.execute("UPDATE canais SET ativo = ?1 WHERE nome = ?2", params![ativo, nome])? > 0)
    }

    pub fn listar_canais(&self) -> Resultado<Vec<CanalInfo>> {
        let mut st = self.con.prepare(
            "SELECT nome, ativo, ultimo_post, ultima_leitura, ultimo_erro, descanso_ate FROM canais ORDER BY nome",
        )?;
        let it = st.query_map([], |r| {
            Ok(CanalInfo {
                nome: r.get(0)?,
                ativo: r.get(1)?,
                ultimo_post: r.get(2)?,
                ultima_leitura: ler_ts(r.get(3)?),
                ultimo_erro: r.get(4)?,
                descanso_ate: ler_ts(r.get(5)?),
            })
        })?;
        Ok(it.collect::<Result<_, _>>()?)
    }

    /// Leitura bem-sucedida: avança o cursor (nunca volta atrás) e limpa o erro.
    pub fn registrar_leitura(&self, nome: &str, ultimo_post: i64, agora: DateTime<Utc>) -> Resultado<()> {
        self.con.execute(
            "UPDATE canais SET ultimo_post = MAX(COALESCE(ultimo_post, 0), ?1), ultima_leitura = ?2,
                    ultimo_erro = NULL, descanso_ate = NULL WHERE nome = ?3",
            params![ultimo_post, ts(agora), nome],
        )?;
        Ok(())
    }

    pub fn registrar_erro(
        &self,
        nome: &str,
        erro: &str,
        descanso_ate: Option<DateTime<Utc>>,
        agora: DateTime<Utc>,
    ) -> Resultado<()> {
        self.con.execute(
            "UPDATE canais SET ultimo_erro = ?1, descanso_ate = ?2, ultima_leitura = ?3 WHERE nome = ?4",
            params![erro, descanso_ate.map(ts), ts(agora), nome],
        )?;
        Ok(())
    }

    // ---------- alertas ----------

    /// Já alertado? Cupom: mesma chave na janela. Produto: mesma chave com preço igual ou menor.
    pub fn ja_alertado(&self, d: &Disparo, agora: DateTime<Utc>) -> Resultado<bool> {
        let janela = if d.preco.is_some() { JANELA_PRODUTO } else { JANELA_CUPOM };
        let menor: Option<Option<i64>> = self
            .con
            .query_row(
                "SELECT MIN(preco) FROM alertas WHERE monitor_id = ?1 AND chave = ?2 AND criado_em >= ?3
                 HAVING COUNT(*) > 0",
                params![d.monitor_id, d.chave, ts(agora - janela)],
                |r| r.get(0),
            )
            .optional()?;
        Ok(match (menor, d.preco) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(None), Some(_)) => true,
            (Some(Some(min)), Some(p)) => p.0 >= min,
        })
    }

    /// Grava o alerta se ele for novo. Devolve o alerta gravado ou `None` se repetido.
    pub fn registrar_se_novo(&self, d: &Disparo, ctx: &Contexto) -> Resultado<Option<Alerta>> {
        if self.ja_alertado(d, ctx.agora)? {
            return Ok(None);
        }
        let loja = d.loja.map(|l| l.slug().to_string());
        self.con.execute(
            "INSERT INTO alertas (monitor_id, chave, preco, titulo, motivo, loja, link, origem, texto, criado_em,
                                  condicoes, publicado_em, nivel)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                d.monitor_id,
                d.chave,
                d.preco.map(|p| p.0),
                d.titulo,
                d.motivo,
                loja,
                ctx.link,
                ctx.origem,
                ctx.texto,
                ts(ctx.agora),
                serde_json::to_string(&d.condicoes).expect("lista serializa"),
                ctx.publicado_em.map(ts),
                d.nivel.map(Nivel::slug)
            ],
        )?;
        Ok(Some(Alerta {
            id: self.con.last_insert_rowid(),
            monitor_id: d.monitor_id,
            chave: d.chave.clone(),
            preco: d.preco,
            nivel: d.nivel,
            titulo: d.titulo.clone(),
            motivo: d.motivo.clone(),
            loja,
            link: ctx.link.to_string(),
            origem: ctx.origem.to_string(),
            texto: ctx.texto.to_string(),
            criado_em: ctx.agora,
            visto: false,
            condicoes: d.condicoes.clone(),
            publicado_em: ctx.publicado_em,
        }))
    }

    pub fn alertas_recentes(&self, limite: usize) -> Resultado<Vec<Alerta>> {
        let mut st = self.con.prepare(
            "SELECT id, monitor_id, chave, preco, titulo, motivo, loja, link, origem, texto, criado_em, visto,
                    condicoes, publicado_em, nivel
             FROM alertas ORDER BY id DESC LIMIT ?1",
        )?;
        let it = st.query_map([limite as i64], |r| {
            Ok(Alerta {
                id: r.get(0)?,
                monitor_id: r.get(1)?,
                chave: r.get(2)?,
                preco: r.get::<_, Option<i64>>(3)?.map(Centavos),
                titulo: r.get(4)?,
                motivo: r.get(5)?,
                loja: r.get(6)?,
                link: r.get(7)?,
                origem: r.get(8)?,
                texto: r.get(9)?,
                criado_em: ler_ts(r.get(10)?).unwrap_or_default(),
                visto: r.get(11)?,
                condicoes: serde_json::from_str(&r.get::<_, String>(12)?).unwrap_or_default(),
                publicado_em: ler_ts(r.get(13)?),
                nivel: r.get::<_, Option<String>>(14)?.and_then(|n| Nivel::de_slug(&n)),
            })
        })?;
        Ok(it.collect::<Result<_, _>>()?)
    }

    /// Os `limite` alertas com preço mais recentes de um monitor, em ordem cronológica.
    /// Se houver mais alertas que `limite`, os mais antigos são descartados.
    /// Retorna vazio para monitor sem alertas ou sem preços registrados.
    pub fn historico_precos(&self, monitor_id: i64, limite: usize) -> Resultado<Vec<HistoricoPrecoItem>> {
        let mut st = self.con.prepare(
            "SELECT preco, nivel, titulo, criado_em FROM (
                 SELECT preco, nivel, titulo, criado_em FROM alertas
                 WHERE monitor_id = ?1 AND preco IS NOT NULL
                 ORDER BY criado_em DESC LIMIT ?2
             ) ORDER BY criado_em ASC",
        )?;
        let it = st.query_map(params![monitor_id, limite as i64], |r| {
            Ok(HistoricoPrecoItem {
                preco: Centavos(r.get::<_, i64>(0)?),
                nivel: r.get::<_, Option<String>>(1)?.and_then(|n| Nivel::de_slug(&n)),
                titulo: r.get(2)?,
                criado_em: ler_ts(r.get(3)?).unwrap_or_default(),
            })
        })?;
        Ok(it.collect::<Result<_, _>>()?)
    }

    pub fn marcar_vistos(&self) -> Resultado<usize> {
        Ok(self.con.execute("UPDATE alertas SET visto = 1 WHERE visto = 0", [])?)
    }

    /// Marca um alerta como visto; `false` se ele não existe ou já estava visto.
    pub fn marcar_visto(&self, id: i64) -> Resultado<bool> {
        Ok(self.con.execute("UPDATE alertas SET visto = 1 WHERE id = ?1 AND visto = 0", [id])? == 1)
    }

    /// Quantos alertas ainda não foram vistos (todos, não só os recentes).
    pub fn nao_vistos(&self) -> Resultado<usize> {
        let n: i64 = self.con.query_row("SELECT COUNT(*) FROM alertas WHERE visto = 0", [], |r| r.get(0))?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    // ---------- cupons conhecidos ----------

    /// Viu o código num post (de cupom ou de produto). Cria o registro se for novo.
    pub fn registrar_cupom_visto(&self, codigo: &str, loja: Option<&str>, quando: DateTime<Utc>) -> Resultado<()> {
        let vazio = serde_json::to_string(&DetalheCodigo { codigo: codigo.into(), ..Default::default() }).expect("serializa");
        self.con.execute(
            "INSERT INTO cupons (codigo, loja, detalhe, primeiro_visto, ultimo_visto) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(codigo) DO UPDATE SET ultimo_visto = MAX(ultimo_visto, excluded.ultimo_visto),
                                               loja = COALESCE(cupons.loja, excluded.loja)",
            params![codigo, loja, vazio, ts(quando)],
        )?;
        Ok(())
    }

    /// Post do próprio cupom, com valor: guarda valor e condições (o mais recente vale).
    pub fn registrar_cupom_conferido(
        &self,
        d: &DetalheCodigo,
        loja: Option<&str>,
        origem: &str,
        quando: DateTime<Utc>,
    ) -> Resultado<()> {
        self.registrar_cupom_visto(&d.codigo, loja, quando)?;
        let mut guardado = d.clone();
        guardado.conferido_em = None;
        guardado.visto_em_ofertas = 0;
        self.con.execute(
            "UPDATE cupons SET detalhe = ?1, conferido_em = ?2, conferido_origem = ?3, loja = COALESCE(?4, loja)
             WHERE codigo = ?5 AND (conferido_em IS NULL OR conferido_em <= ?2)",
            params![serde_json::to_string(&guardado).expect("serializa"), ts(quando), origem, loja, d.codigo],
        )?;
        Ok(())
    }

    /// O código apareceu numa oferta de produto. `oferta` identifica o produto (mesma
    /// oferta em dois canais conta uma vez).
    pub fn registrar_cupom_em_oferta(
        &self,
        codigo: &str,
        loja: Option<&str>,
        oferta: &str,
        titulo: &str,
        link: &str,
        quando: DateTime<Utc>,
    ) -> Resultado<()> {
        self.registrar_cupom_visto(codigo, loja, quando)?;
        self.con.execute(
            "INSERT OR IGNORE INTO cupom_ofertas (codigo, oferta, titulo, link, visto_em) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![codigo, oferta, titulo, link, ts(quando)],
        )?;
        Ok(())
    }

    pub fn cupom(&self, codigo: &str) -> Resultado<Option<CupomConhecido>> {
        let mut v = self.ler_cupons("WHERE codigo = ?1", params![codigo])?;
        Ok(v.pop())
    }

    fn ler_cupons(&self, filtro: &str, p: &[&dyn rusqlite::ToSql]) -> Resultado<Vec<CupomConhecido>> {
        let mut st = self.con.prepare(&format!(
            "SELECT codigo, loja, detalhe, conferido_em, conferido_origem, primeiro_visto, ultimo_visto FROM cupons {filtro}"
        ))?;
        let linhas = st.query_map(p, |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for l in linhas {
            let (codigo, loja, detalhe, conferido_em, conferido_origem, primeiro, ultimo) = l?;
            let detalhe = serde_json::from_str(&detalhe)
                .unwrap_or_else(|_| DetalheCodigo { codigo: codigo.clone(), ..Default::default() });
            let mut st = self.con.prepare_cached(
                "SELECT titulo, link, visto_em FROM cupom_ofertas WHERE codigo = ?1 ORDER BY visto_em DESC",
            )?;
            let ofertas = st
                .query_map([&codigo], |r| {
                    Ok(OfertaComCupom {
                        titulo: r.get(0)?,
                        link: r.get(1)?,
                        visto_em: ler_ts(r.get(2)?).unwrap_or_default(),
                    })
                })?
                .collect::<Result<_, _>>()?;
            out.push(CupomConhecido {
                codigo,
                loja,
                detalhe,
                conferido_em: ler_ts(conferido_em),
                conferido_origem,
                ofertas,
                primeiro_visto: ler_ts(Some(primeiro)).unwrap_or_default(),
                ultimo_visto: ler_ts(Some(ultimo)).unwrap_or_default(),
            });
        }
        Ok(out)
    }

    // ---------- config ----------

    pub fn config(&self, chave: &str) -> Resultado<Option<String>> {
        Ok(self.con.query_row("SELECT valor FROM config WHERE chave = ?1", [chave], |r| r.get(0)).optional()?)
    }

    /// No primeiro uso cadastra [`CANAIS_INICIAIS`]. Só roda uma vez: se o usuário
    /// remover canais depois, eles não voltam. Devolve quantos foram cadastrados.
    pub fn semear_canais_iniciais(&self) -> Resultado<usize> {
        if self.config("canais_semeados")?.is_some() {
            return Ok(0);
        }
        let mut n = 0;
        for c in CANAIS_INICIAIS {
            n += usize::from(self.adicionar_canal(c)?);
        }
        self.definir_config("canais_semeados", "1")?;
        Ok(n)
    }

    pub fn definir_config(&self, chave: &str, valor: &str) -> Resultado<()> {
        self.con.execute(
            "INSERT INTO config (chave, valor) VALUES (?1, ?2) ON CONFLICT(chave) DO UPDATE SET valor = excluded.valor",
            params![chave, valor],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use promo_core::termos::CasamentoCfg;

    fn agora() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-04T15:00:00Z").unwrap().with_timezone(&Utc)
    }

    fn cfg_barra() -> MonitorCfg {
        MonitorCfg {
            nome: "Barra".into(),
            casamento: CasamentoCfg { algum: vec!["domyos".into()], ..Default::default() },
            preco_max: Some(Centavos::de_reais(240)),
            ..Default::default()
        }
    }

    fn disparo(chave: &str, preco: Option<i64>) -> Disparo {
        Disparo {
            monitor_id: 1,
            chave: chave.into(),
            preco: preco.map(Centavos),
            nivel: preco.map(|_| Nivel::Quente),
            titulo: "t".into(),
            motivo: "m".into(),
            loja: None,
            condicoes: vec!["só no app".into()],
        }
    }

    fn ctx(agora: DateTime<Utc>) -> Contexto<'static> {
        Contexto { link: "https://x", origem: "@canal", texto: "texto", agora, publicado_em: Some(agora - Duration::hours(5)) }
    }

    #[test]
    fn monitor_crud_com_validacao() {
        let s = Store::em_memoria().unwrap();
        let id = s.salvar_monitor(&cfg_barra(), agora()).unwrap();
        assert_eq!(id, 1);
        let lista = s.listar_monitores().unwrap();
        assert_eq!(lista[0].id, 1);
        assert_eq!(lista[0].nome, "Barra");

        let mut alterado = lista[0].clone();
        alterado.preco_max = Some(Centavos::de_reais(200));
        s.salvar_monitor(&alterado, agora()).unwrap();
        assert_eq!(s.listar_monitores().unwrap()[0].preco_max, Some(Centavos(20000)));

        let invalido = MonitorCfg { nome: "sem preço nem desconto".into(), ..Default::default() };
        assert!(matches!(s.salvar_monitor(&invalido, agora()), Err(ErroStore::Monitor(_))));
        assert!(matches!(
            s.salvar_monitor(&MonitorCfg { id: 99, ..cfg_barra() }, agora()),
            Err(ErroStore::MonitorInexistente(99))
        ));
        assert_eq!(s.monitores_ativos().unwrap().len(), 1);
        assert!(s.remover_monitor(1).unwrap());
        assert!(s.listar_monitores().unwrap().is_empty());
    }

    #[test]
    fn cursor_nunca_volta() {
        let s = Store::em_memoria().unwrap();
        assert!(s.adicionar_canal("focandoeletro").unwrap());
        assert!(!s.adicionar_canal("FocandoEletro").unwrap()); // mesmo canal (sem caixa)
        s.registrar_leitura("focandoeletro", 100, agora()).unwrap();
        s.registrar_leitura("focandoeletro", 90, agora()).unwrap();
        let c = &s.listar_canais().unwrap()[0];
        assert_eq!(c.ultimo_post, Some(100));
        s.registrar_erro("focandoeletro", "HTTP 429", Some(agora() + Duration::minutes(15)), agora()).unwrap();
        let c = &s.listar_canais().unwrap()[0];
        assert_eq!(c.ultimo_erro.as_deref(), Some("HTTP 429"));
        assert_eq!(c.descanso_ate, Some(agora() + Duration::minutes(15)));
    }

    #[test]
    fn dedupe_de_cupom() {
        let s = Store::em_memoria().unwrap();
        let d = disparo("cupom:VFMELI", None);
        assert!(s.registrar_se_novo(&d, &ctx(agora())).unwrap().is_some());
        assert!(s.registrar_se_novo(&d, &ctx(agora())).unwrap().is_none());
        // passou a janela: o mesmo código volta a valer como novo
        assert!(s.registrar_se_novo(&d, &ctx(agora() + Duration::days(8))).unwrap().is_some());
    }

    #[test]
    fn produto_so_realerta_se_cair() {
        let s = Store::em_memoria().unwrap();
        let c = ctx(agora());
        assert!(s.registrar_se_novo(&disparo("produto:x", Some(22990)), &c).unwrap().is_some());
        assert!(s.registrar_se_novo(&disparo("produto:x", Some(22990)), &c).unwrap().is_none());
        assert!(s.registrar_se_novo(&disparo("produto:x", Some(23500)), &c).unwrap().is_none());
        assert!(s.registrar_se_novo(&disparo("produto:x", Some(21990)), &c).unwrap().is_some());
        assert!(s.registrar_se_novo(&disparo("produto:y", Some(30000)), &c).unwrap().is_some());
        let recentes = s.alertas_recentes(10).unwrap();
        assert_eq!(recentes.len(), 3);
        assert_eq!(recentes[0].chave, "produto:y");
        assert_eq!(recentes[0].nivel, Some(Nivel::Quente));
        assert_eq!(s.nao_vistos().unwrap(), 3);
        assert!(s.marcar_visto(recentes[0].id).unwrap());
        assert!(!s.marcar_visto(recentes[0].id).unwrap(), "já estava visto");
        assert!(!s.marcar_visto(9999).unwrap(), "não existe");
        assert_eq!(s.nao_vistos().unwrap(), 2);
        assert_eq!(s.marcar_vistos().unwrap(), 2);
        assert_eq!(s.nao_vistos().unwrap(), 0);
    }

    #[test]
    fn persiste_em_arquivo_e_migra_uma_vez() {
        let dir = std::env::temp_dir().join(format!("promo-store-teste-{}", std::process::id()));
        let caminho = dir.join("promo.db");
        let _ = std::fs::remove_file(&caminho);
        {
            let s = Store::abrir(&caminho).unwrap();
            s.salvar_monitor(&cfg_barra(), agora()).unwrap();
            s.definir_config("iniciar_com_windows", "false").unwrap();
        }
        let s = Store::abrir(&caminho).unwrap();
        assert_eq!(s.listar_monitores().unwrap().len(), 1);
        assert_eq!(s.config("iniciar_com_windows").unwrap().as_deref(), Some("false"));
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn semeia_canais_so_uma_vez() {
        let s = Store::em_memoria().unwrap();
        assert_eq!(s.semear_canais_iniciais().unwrap(), CANAIS_INICIAIS.len());
        s.remover_canal("pechinchou").unwrap();
        assert_eq!(s.semear_canais_iniciais().unwrap(), 0);
        assert_eq!(s.listar_canais().unwrap().len(), CANAIS_INICIAIS.len() - 1);
    }

    fn pesquisa() -> PesquisaPreco {
        PesquisaPreco {
            produto: "Barra Domyos".into(),
            preco_max: Centavos(29900),
            termometro: Some(promo_core::Termometro { pelando: Centavos(22990), quente: Centavos(25500), morno: Centavos(28000) }),
            menor_visto: Some(Centavos(21999)),
            preco_tipico: Some(Centavos(29900)),
            confianca: promo_core::Confianca::Media,
            justificativa: "mínimo em outubro".into(),
            fontes: vec![promo_core::Fonte {
                url: "https://www.zoom.com.br/x".into(),
                descricao: "Zoom".into(),
                preco: Some(Centavos(21999)),
                quando: Some("out/2026".into()),
            }],
            termos: Some(promo_core::TermosSugeridos { todos: vec!["barra".into(), "domyos".into()], nenhum: vec![] }),
        }
    }

    #[test]
    fn pesquisa_gravada_e_aplicada_no_monitor() {
        let s = Store::em_memoria().unwrap();
        let m = s.salvar_monitor(&cfg_barra(), agora()).unwrap();
        let p = s.registrar_pesquisa(&pesquisa(), None, Some(0.2), agora()).unwrap();
        let cfg = s.aplicar_pesquisa(p, m, agora()).unwrap();
        assert_eq!(cfg.preco_max, Some(Centavos(29900)));
        assert_eq!(cfg.termometro, pesquisa().termometro);
        assert_eq!(s.monitor(m).unwrap(), cfg);
        let lista = s.pesquisas(Some(m), 10).unwrap();
        assert_eq!(lista.len(), 1);
        assert!(lista[0].aplicada);
        assert_eq!(lista[0].pesquisa, pesquisa());
        assert_eq!(lista[0].custo_usd, Some(0.2));
        // apagar o monitor mantém o registro da pesquisa, só solta o vínculo
        s.remover_monitor(m).unwrap();
        assert_eq!(s.pesquisas(None, 10).unwrap()[0].monitor_id, None);
    }

    #[test]
    fn pesquisa_nao_vai_para_monitor_de_cupom_nem_inexistente() {
        let s = Store::em_memoria().unwrap();
        let cupom = MonitorCfg { nome: "Cupons".into(), tipo: TipoMonitor::Cupom, ..Default::default() };
        let m = s.salvar_monitor(&cupom, agora()).unwrap();
        let p = s.registrar_pesquisa(&pesquisa(), None, None, agora()).unwrap();
        assert!(matches!(s.aplicar_pesquisa(p, m, agora()), Err(ErroStore::PesquisaEmMonitorDeCupom)));
        assert!(matches!(s.aplicar_pesquisa(p, 99, agora()), Err(ErroStore::MonitorInexistente(99))));
        assert!(matches!(s.aplicar_pesquisa(42, m, agora()), Err(ErroStore::PesquisaInexistente(42))));
        assert!(s.registrar_pesquisa(&pesquisa(), Some(99), None, agora()).is_err());
    }

    #[test]
    fn historico_precos_do_monitor() {
        let s = Store::em_memoria().unwrap();
        let mid = s.salvar_monitor(&cfg_barra(), agora()).unwrap();
        assert_eq!(mid, 1);

        // alerta com preço
        s.registrar_se_novo(&disparo("produto:a", Some(25000)), &ctx(agora())).unwrap();
        // alerta sem preço — deve ser excluído do histórico
        s.registrar_se_novo(&disparo("produto:sem_preco", None), &ctx(agora())).unwrap();
        // alerta com preço menor, registrado depois
        let depois = agora() + Duration::hours(2);
        let d2 = Disparo {
            monitor_id: 1,
            chave: "produto:b".into(),
            preco: Some(Centavos(22000)),
            nivel: Some(Nivel::Pelando),
            titulo: "Oferta barata".into(),
            motivo: "m".into(),
            loja: None,
            condicoes: vec![],
        };
        s.registrar_se_novo(&d2, &Contexto { link: "https://x", origem: "@c", texto: "t", agora: depois, publicado_em: None }).unwrap();

        let hist = s.historico_precos(1, 100).unwrap();
        // só os 2 com preço, em ordem cronológica
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].preco, Centavos(25000));
        assert_eq!(hist[1].preco, Centavos(22000));
        assert_eq!(hist[1].nivel, Some(Nivel::Pelando));
        assert_eq!(hist[1].titulo, "Oferta barata");

        // limite menor que o total → retorna os mais recentes em ordem cronológica
        let hist1 = s.historico_precos(1, 1).unwrap();
        assert_eq!(hist1.len(), 1);
        assert_eq!(hist1[0].preco, Centavos(22000), "limite 1 deve trazer o mais recente");

        // monitor sem alertas → vazio (sem erro)
        let mid2 = s.salvar_monitor(&cfg_barra(), agora()).unwrap();
        assert!(s.historico_precos(mid2, 100).unwrap().is_empty());

        // monitor inexistente → vazio (sem erro)
        assert!(s.historico_precos(99, 100).unwrap().is_empty());
    }

    #[test]
    fn alerta_guarda_condicoes_e_quando_foi_publicado() {
        let s = Store::em_memoria().unwrap();
        s.registrar_se_novo(&disparo("cupom:X", None), &ctx(agora())).unwrap();
        let a = &s.alertas_recentes(1).unwrap()[0];
        assert_eq!(a.condicoes, ["só no app"]);
        assert_eq!(a.publicado_em, Some(agora() - Duration::hours(5)));
    }

    #[test]
    fn cupom_conhecido_conferido_e_ofertas() {
        let s = Store::em_memoria().unwrap();
        assert!(s.cupom("PROMOTECHCASA").unwrap().is_none());
        // primeiro aparece em duas ofertas (uma delas repetida em outro canal)
        for (oferta, t) in [("MLB1", "Purificador"), ("MLB2", "Adega"), ("MLB1", "Purificador")] {
            s.registrar_cupom_em_oferta("PROMOTECHCASA", Some("mercadolivre"), oferta, t, "https://meli.la/x", agora()).unwrap();
        }
        let c = s.cupom("PROMOTECHCASA").unwrap().unwrap();
        assert_eq!(c.ofertas.len(), 2);
        assert!(c.conferido_em.is_none());
        assert!(!c.detalhe.tem_valor());
        // depois o post do próprio cupom traz valor e condições
        let d = DetalheCodigo {
            codigo: "PROMOTECHCASA".into(),
            off_pct: Some(10),
            teto: Some(Centavos::de_reais(150)),
            condicoes: vec!["Tecnologia e Eletrodom".into()],
            ..Default::default()
        };
        let depois = agora() + Duration::hours(1);
        s.registrar_cupom_conferido(&d, None, "@focandoeletro", depois).unwrap();
        // um post mais antigo (recuperado depois) não sobrescreve o mais novo
        let velho = DetalheCodigo { off_pct: Some(5), ..d.clone() };
        s.registrar_cupom_conferido(&velho, None, "@outro", agora()).unwrap();
        let c = s.cupom("PROMOTECHCASA").unwrap().unwrap();
        assert_eq!(c.detalhe, d);
        assert_eq!(c.conferido_em, Some(depois));
        assert_eq!(c.conferido_origem.as_deref(), Some("@focandoeletro"));
        assert_eq!(c.loja.as_deref(), Some("mercadolivre"));
        assert_eq!(c.ultimo_visto, depois);
    }
}
