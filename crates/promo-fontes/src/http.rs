//! Cliente HTTP simples (sem imitar navegador, sem cookie copiado), com timeout e erro explícito.

use std::time::Duration;

pub const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Identificação honesta, usada nas buscas em sites de terceiros (Pelando).
pub const USER_AGENT_PROPRIO: &str = "PromoPlatform/0.1 (monitor pessoal de promocoes; uso nao comercial)";

#[derive(Debug, thiserror::Error)]
pub enum ErroHttp {
    #[error("HTTP {status} em {url}")]
    Status { url: String, status: u16 },
    #[error("falha de rede em {url}: {erro}")]
    Rede { url: String, erro: String },
}

impl ErroHttp {
    /// 403/429/503: a fonte pediu para parar. Quem chama deve descansar essa fonte.
    pub fn bloqueio(&self) -> bool {
        matches!(self, ErroHttp::Status { status: 403 | 429 | 503, .. })
    }
}

#[derive(Clone)]
pub struct Cliente {
    agente: ureq::Agent,
}

impl Default for Cliente {
    fn default() -> Self {
        Self::new(Duration::from_secs(20))
    }
}

impl Cliente {
    pub fn new(timeout: Duration) -> Self {
        Self::com_agente(timeout, USER_AGENT)
    }

    /// Cliente que se identifica como o próprio app (não como navegador).
    pub fn identificado() -> Self {
        Self::com_agente(Duration::from_secs(20), USER_AGENT_PROPRIO)
    }

    fn com_agente(timeout: Duration, ua: &str) -> Self {
        let cfg = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .user_agent(ua)
            .build();
        Cliente { agente: cfg.into() }
    }

    pub fn get_texto(&self, url: &str) -> Result<String, ErroHttp> {
        let rede = |e: ureq::Error| ErroHttp::Rede { url: url.to_string(), erro: e.to_string() };
        let mut resp = self
            .agente
            .get(url)
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .header("Accept-Language", "pt-BR,pt;q=0.9,en-US;q=0.7,en;q=0.6")
            .call()
            .map_err(rede)?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(ErroHttp::Status { url: url.to_string(), status });
        }
        resp.body_mut().with_config().limit(8 * 1024 * 1024).read_to_string().map_err(rede)
    }
}
