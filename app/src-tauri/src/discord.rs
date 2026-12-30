//! Envio de alertas via webhook do Discord.
//!
//! Segurança:
//! - A URL é tratada como segredo: nunca vai a log nem a mensagem de erro.
//! - Só aceita https em hosts oficiais do Discord, sem seguir redirecionamento.
//! - Posts usam `allowed_mentions: {parse: []}` para bloquear menções.
//! - Todo texto de entrada é truncado nos limites do Discord.

use chrono::{DateTime, Utc};
use promo_core::{Centavos, Nivel};
use promo_store::Store;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

pub const CHAVE_WEBHOOK: &str = "discord_webhook_url";
pub const CHAVE_ATIVO: &str = "discord_ativo";
const CHAVE_DESCANSO: &str = "discord_descanso_ate";

/// Hosts oficiais aceitos (sem seguir redirecionamento).
const HOSTS: &[&str] = &["discord.com", "discordapp.com"];
const PREFIXO_PATH: &str = "/api/webhooks/";

/// Limite do campo `content` do Discord (codepoints Unicode).
pub const LIMITE_CONTENT: usize = 2000;

const TIMEOUT: Duration = Duration::from_secs(10);

// ---------- config ----------

pub fn webhook_url(store: &Store) -> Option<String> {
    store.config(CHAVE_WEBHOOK).ok().flatten()
}

pub fn ativo(store: &Store) -> bool {
    store.config(CHAVE_ATIVO).ok().flatten().as_deref() == Some("1")
}

fn descanso_ate(store: &Store) -> Option<DateTime<Utc>> {
    store
        .config(CHAVE_DESCANSO)
        .ok()
        .flatten()
        .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
        .map(|d| d.with_timezone(&Utc))
}

// ---------- validação ----------

/// Valida se a string é um webhook legítimo do Discord.
/// Devolve `Err` com mensagem que nunca contém a URL recebida.
pub fn validar_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.chars().any(char::is_whitespace) {
        return Err("URL não pode conter espaços".into());
    }
    if !url.starts_with("https://") {
        return Err("o webhook do Discord precisa usar https".into());
    }
    let sem_scheme = &url["https://".len()..];
    let host_e_resto = sem_scheme;
    let host_com_porta = host_e_resto.split('/').next().unwrap_or("");
    // remove porta (:443 etc.)
    let host = host_com_porta.split(':').next().unwrap_or("");
    if !HOSTS.contains(&host) {
        return Err("URL não é de um host oficial do Discord".into());
    }
    let caminho = host_e_resto
        .find('/')
        .map(|i| &host_e_resto[i..])
        .unwrap_or("");
    if !caminho.starts_with(PREFIXO_PATH) {
        return Err("URL não parece ser um webhook do Discord (/api/webhooks/…)".into());
    }
    Ok(())
}

// ---------- formatação ----------

/// Trunca na fronteira de codepoints Unicode, sem exceder `limite`.
pub fn truncar(s: &str, limite: usize) -> String {
    s.chars().take(limite).collect()
}

/// Formata a mensagem que será enviada para o Discord.
pub fn formatar_mensagem(
    titulo: &str,
    preco: Option<Centavos>,
    nivel: Option<Nivel>,
    motivo: &str,
    link: &str,
) -> String {
    let preco_txt = preco.map(|p| format!(" — {p}")).unwrap_or_default();
    let nivel_txt = nivel.map(|n| format!(" 🌡 {}", n.nome())).unwrap_or_default();
    // link por último para não aparecer dentro do truncamento
    let cabecalho = format!("**{titulo}**{preco_txt}{nivel_txt}\n{motivo}");
    let cabecalho = truncar(&cabecalho, LIMITE_CONTENT - 1 - link.chars().count().min(200));
    format!("{cabecalho}\n{}", truncar(link, 200))
}

// ---------- envio ----------

#[derive(Debug)]
pub(crate) enum ErroEnvio {
    Rede,
    RateLimit(u64),
    Status(u16),
}

/// Envia uma mensagem para o webhook. Não valida o host: a validação é feita ao salvar.
pub(crate) fn postar(agente: &ureq::Agent, url: &str, content: &str) -> Result<(), ErroEnvio> {
    let corpo = json!({
        "content": content,
        "allowed_mentions": { "parse": [] }
    })
    .to_string();

    let resp = agente
        .post(url)
        .header("Content-Type", "application/json")
        .send(corpo.as_bytes())
        .map_err(|_| ErroEnvio::Rede)?;

    let status = resp.status().as_u16();
    match status {
        200 | 204 => Ok(()),
        429 => {
            let secs: u64 = resp
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.split('.').next())
                .and_then(|s| s.parse().ok())
                .unwrap_or(60);
            Err(ErroEnvio::RateLimit(secs))
        }
        s => Err(ErroEnvio::Status(s)),
    }
}

fn novo_agente() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into()
}

/// Manda uma mensagem de teste; devolve `Err` genérico sem expor a URL.
pub fn enviar_teste(url: &str) -> Result<(), ()> {
    let agente = novo_agente();
    let msg = truncar("🔔 Promo: webhook do Discord configurado com sucesso!", LIMITE_CONTENT);
    postar(&agente, url, &msg).map_err(|_| ())
}

/// Envia os novos alertas para o Discord em thread separada (não bloqueia a rodada).
/// Lê a URL e o estado de descanso do `store` *antes* de spawnar, para não precisar
/// passar o `Store` (que não é Sync) para a thread.
pub fn notificar_em_fundo(
    store: &Store,
    mensagens: Vec<String>,
    db: &Path,
) {
    if mensagens.is_empty() {
        return;
    }
    // Lê configuração enquanto ainda temos o store; a thread recebe só strings.
    let url = match webhook_url(store) {
        Some(u) => u,
        None => return,
    };
    if !ativo(store) {
        return;
    }
    let ainda_descansando = descanso_ate(store)
        .is_some_and(|d| d > Utc::now());
    if ainda_descansando {
        return;
    }
    let db = db.to_path_buf();
    std::thread::spawn(move || {
        let agente = novo_agente();
        for msg in &mensagens {
            match postar(&agente, &url, msg) {
                Ok(()) => {}
                Err(ErroEnvio::RateLimit(secs)) => {
                    let ate = Utc::now() + chrono::Duration::seconds(secs.max(60) as i64);
                    // Abre conexão própria para gravar o descanso (Store não é Sync).
                    if let Ok(s) = Store::abrir(&db) {
                        let _ = s.definir_config(CHAVE_DESCANSO, &ate.to_rfc3339());
                    }
                    break; // não reenvia; a próxima rodada respeitará o descanso
                }
                Err(ErroEnvio::Status(codigo)) => {
                    // Falha silenciosa: só o código HTTP (sem URL) vai ao log.
                    eprintln!("discord: resposta inesperada {codigo}");
                }
                Err(ErroEnvio::Rede) => {
                    // falha de rede silenciosa: a URL não vai ao log
                }
            }
        }
    });
}

// ---------- testes ----------

#[cfg(test)]
mod testes {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    /// Servidor HTTP mínimo que aceita uma requisição, devolve `resposta` e retorna o corpo.
    fn servidor_one_shot(resposta: String) -> (String, thread::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let porta = listener.local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{porta}/api/webhooks/test/token");
        let handle = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut content_length = 0usize;
            loop {
                let mut linha = String::new();
                reader.read_line(&mut linha).unwrap();
                if linha == "\r\n" {
                    break;
                }
                if linha.to_lowercase().starts_with("content-length:") {
                    content_length = linha
                        .split(':')
                        .nth(1)
                        .unwrap_or("")
                        .trim()
                        .parse()
                        .unwrap_or(0);
                }
            }
            let mut corpo = vec![0u8; content_length];
            use std::io::Read;
            reader.read_exact(&mut corpo).unwrap();
            stream
                .try_clone()
                .unwrap()
                .write_all(resposta.as_bytes())
                .unwrap();
            corpo
        });
        (url, handle)
    }

    fn agente_teste() -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into()
    }

    #[test]
    fn valida_url_corretamente() {
        assert!(validar_url("https://discord.com/api/webhooks/123/abc").is_ok());
        assert!(validar_url("https://discordapp.com/api/webhooks/123/abc").is_ok());
        // http proibido
        assert!(validar_url("http://discord.com/api/webhooks/123/abc").is_err());
        // host errado
        assert!(validar_url("https://evil.com/api/webhooks/123/abc").is_err());
        // subdomínio falso
        assert!(validar_url("https://discord.com.evil.com/api/webhooks/123/abc").is_err());
        // caminho errado
        assert!(validar_url("https://discord.com/not/webhooks/123/abc").is_err());
        // espaço na URL
        assert!(validar_url("https://discord.com/api/webhooks/123 abc").is_err());
    }

    #[test]
    fn envia_payload_e_recebe_204() {
        let resp = "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_string();
        let (url, handle) = servidor_one_shot(resp);
        let agente = agente_teste();
        let r = postar(&agente, &url, "Teste do Promo");
        assert!(r.is_ok(), "{r:?}");
        let corpo = handle.join().unwrap();
        let v: serde_json::Value = serde_json::from_slice(&corpo).unwrap();
        assert_eq!(v["content"], "Teste do Promo");
        // allowed_mentions deve bloquear menções
        assert_eq!(v["allowed_mentions"]["parse"], serde_json::json!([]));
    }

    #[test]
    fn respeita_429_com_retry_after() {
        let resp = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 30\r\nContent-Length: 0\r\n\r\n"
            .to_string();
        let (url, handle) = servidor_one_shot(resp);
        let agente = agente_teste();
        let r = postar(&agente, &url, "Teste");
        assert!(matches!(r, Err(ErroEnvio::RateLimit(30))), "{r:?}");
        handle.join().unwrap();
    }

    #[test]
    fn trunca_no_limite_de_codepoints() {
        // caractere multibyte (emoji = 1 codepoint, mas vários bytes)
        let longo: String = "🔥".repeat(2500);
        let truncado = truncar(&longo, LIMITE_CONTENT);
        assert_eq!(truncado.chars().count(), LIMITE_CONTENT);
        // string curta não é alterada
        let curta = "abc";
        assert_eq!(truncar(curta, LIMITE_CONTENT), curta);
    }

    #[test]
    fn erro_de_rede_nao_inclui_url_na_mensagem() {
        // Porta fechada → erro de rede
        let agente = agente_teste();
        let r = postar(&agente, "http://127.0.0.1:1/api/webhooks/x/y", "msg");
        // Só verifica que é Err::Rede; a mensagem de erro (ErroEnvio) não expõe a URL.
        assert!(matches!(r, Err(ErroEnvio::Rede)));
    }

    #[test]
    fn status_inesperado_e_erro() {
        let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n".to_string();
        let (url, handle) = servidor_one_shot(resp);
        let agente = agente_teste();
        let r = postar(&agente, &url, "msg");
        assert!(matches!(r, Err(ErroEnvio::Status(500))), "{r:?}");
        handle.join().unwrap();
    }
}
