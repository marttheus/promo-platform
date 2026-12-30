//! Envio de alertas via webhook do Discord.
//!
//! Segurança:
//! - A URL é tratada como segredo: nunca vai a log nem a mensagem de erro.
//! - Só aceita https em hosts oficiais do Discord, sem seguir redirecionamento.
//! - Rejeita userinfo e porta diferente de 443.
//! - Posts usam `allowed_mentions: {parse: []}` para bloquear menções.
//! - Todo texto de entrada é truncado nos limites do Discord.
//! - Título e motivo têm o markdown do Discord escapado.

use promo_core::{Centavos, Nivel};
use promo_store::Store;
use serde_json::json;
use std::time::Duration;

pub const CHAVE_WEBHOOK: &str = "discord_webhook_url";
pub const CHAVE_ATIVO: &str = "discord_ativo";

/// Hosts oficiais aceitos (sem seguir redirecionamento).
const HOSTS: &[&str] = &["discord.com", "discordapp.com"];
const PREFIXO_PATH: &str = "/api/webhooks/";

/// Limite do campo `content` do Discord (codepoints Unicode).
pub const LIMITE_CONTENT: usize = 2000;

/// Tempo máximo que a thread de envio aguarda um Retry-After antes de desistir.
const TETO_DESCANSO: Duration = Duration::from_secs(120);

const TIMEOUT: Duration = Duration::from_secs(10);

// ---------- config ----------

pub fn webhook_url(store: &Store) -> Option<String> {
    store
        .config(CHAVE_WEBHOOK)
        .ok()
        .flatten()
        .filter(|u| !u.is_empty())
}

pub fn ativo(store: &Store) -> bool {
    store.config(CHAVE_ATIVO).ok().flatten().as_deref() == Some("1")
}

// ---------- validação ----------

/// Valida se a string é um webhook legítimo do Discord.
/// Devolve `Err` com mensagem que nunca contém a URL recebida.
/// Rejeita userinfo, porta diferente de 443 e qualquer host não-oficial.
pub fn validar_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.chars().any(char::is_whitespace) {
        return Err("URL não pode conter espaços".into());
    }
    if !url.starts_with("https://") {
        return Err("o webhook do Discord precisa usar https".into());
    }
    let sem_scheme = &url["https://".len()..];
    // Separar authority (host + porta) do caminho.
    let (autoridade, caminho) = match sem_scheme.find('/') {
        Some(i) => (&sem_scheme[..i], &sem_scheme[i..]),
        None => (sem_scheme, ""),
    };
    // Rejeitar userinfo: qualquer @ na authority indica user:senha@ ou user@.
    if autoridade.contains('@') {
        return Err("URL não pode conter userinfo (@)".into());
    }
    // Separar host e porta com rfind para não confundir ':' do userinfo (já barrado acima).
    let (host, porta) = match autoridade.rfind(':') {
        Some(i) => (&autoridade[..i], Some(&autoridade[i + 1..])),
        None => (autoridade, None),
    };
    // Só permite porta ausente (443 implícito) ou explicitamente 443.
    if let Some(p) = porta
        && p != "443"
    {
        return Err("o webhook do Discord precisa usar a porta padrão (443)".into());
    }
    if !HOSTS.contains(&host) {
        return Err("URL não é de um host oficial do Discord".into());
    }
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

/// Escapa os caracteres especiais do markdown do Discord.
/// Inclui `[` e `]` / `(` e `)` para evitar links mascarados com texto de posts não confiáveis.
pub fn escapar_markdown(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if matches!(c, '\\' | '*' | '_' | '~' | '`' | '|' | '>' | '[' | ']' | '(' | ')' | '#') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Formata a mensagem que será enviada para o Discord.
/// O link é mantido íntegro; só o texto do cabeçalho é truncado.
/// Título e motivo têm o markdown escapado.
pub fn formatar_mensagem(
    titulo: &str,
    preco: Option<Centavos>,
    nivel: Option<Nivel>,
    motivo: &str,
    link: &str,
) -> String {
    let titulo_esc = escapar_markdown(titulo);
    let motivo_esc = escapar_markdown(motivo);
    let preco_txt = preco.map(|p| format!(" — {p}")).unwrap_or_default();
    let nivel_txt = nivel.map(|n| format!(" 🌡 {}", n.nome())).unwrap_or_default();
    let cabecalho = format!("**{titulo_esc}**{preco_txt}{nivel_txt}\n{motivo_esc}");
    // Reserva espaço para o link (íntegro) + '\n' separador; trunca só o texto.
    let link_len = link.chars().count();
    let cabecalho_max = LIMITE_CONTENT.saturating_sub(link_len + 1);
    let cabecalho = truncar(&cabecalho, cabecalho_max);
    format!("{cabecalho}\n{link}")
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

/// Envia um lote de mensagens, respeitando 429:
/// ao receber rate limit com Retry-After dentro do teto, aguarda e tenta mais uma vez.
/// Se ainda assim receber 429, ou o Retry-After exceder o teto, registra quantas
/// mensagens ficaram de fora (sem a URL) e interrompe.
fn enviar_lote(agente: &ureq::Agent, url: &str, mensagens: &[String]) {
    let mut i = 0;
    while i < mensagens.len() {
        match postar(agente, url, &mensagens[i]) {
            Ok(()) => {
                i += 1;
            }
            Err(ErroEnvio::RateLimit(secs)) => {
                let espera = Duration::from_secs(secs.max(1));
                if espera > TETO_DESCANSO {
                    let restantes = mensagens.len() - i;
                    eprintln!(
                        "discord: {restantes} mensagem(ns) não entregue(s) \
                         (Retry-After excede o teto)"
                    );
                    return;
                }
                std::thread::sleep(espera);
                // Uma segunda tentativa para a mesma mensagem.
                match postar(agente, url, &mensagens[i]) {
                    Ok(()) => {
                        i += 1;
                    }
                    Err(ErroEnvio::RateLimit(_)) => {
                        let restantes = mensagens.len() - i;
                        eprintln!(
                            "discord: {restantes} mensagem(ns) não entregue(s) \
                             por rate limit persistente"
                        );
                        return;
                    }
                    Err(ErroEnvio::Status(codigo)) => {
                        eprintln!("discord: resposta inesperada {codigo}");
                        i += 1;
                    }
                    Err(ErroEnvio::Rede) => {
                        i += 1;
                    }
                }
            }
            Err(ErroEnvio::Status(codigo)) => {
                eprintln!("discord: resposta inesperada {codigo}");
                i += 1;
            }
            Err(ErroEnvio::Rede) => {
                i += 1;
            }
        }
    }
}

/// Envia os novos alertas para o Discord em thread separada (não bloqueia a rodada).
/// Lê a URL e o estado ativo do `store` antes de spawnar.
///
/// Se o app fechar antes da thread terminar, as mensagens em voo são descartadas —
/// a thread não tem como concluir após o processo encerrar.
pub fn notificar_em_fundo(store: &Store, mensagens: Vec<String>) {
    if mensagens.is_empty() {
        return;
    }
    let url = match webhook_url(store) {
        Some(u) => u,
        None => return,
    };
    if !ativo(store) {
        return;
    }
    std::thread::spawn(move || {
        let agente = novo_agente();
        enviar_lote(&agente, &url, &mensagens);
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

    /// Servidor HTTP mínimo que aceita `respostas.len()` requisições em sequência.
    fn servidor_multi_shot(respostas: Vec<String>) -> (String, thread::JoinHandle<Vec<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let porta = listener.local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{porta}/api/webhooks/test/token");
        let handle = thread::spawn(move || {
            let mut corpos = Vec::new();
            for resposta in respostas {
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
                corpos.push(corpo);
            }
            corpos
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
        assert!(validar_url("https://discord.com:443/api/webhooks/123/abc").is_ok());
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
        // bypass com userinfo: discord.com:x@evil.com → host seria evil.com
        assert!(validar_url("https://discord.com:x@evil.com/api/webhooks/1/a").is_err());
        // porta diferente de 443
        assert!(validar_url("https://discord.com:8080/api/webhooks/123/abc").is_err());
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
    fn retenta_mensagem_apos_429_recuperavel() {
        // 429 com Retry-After: 1 → aguarda → 204 na segunda tentativa
        let respostas = vec![
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n"
                .to_string(),
            "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_string(),
        ];
        let (url, handle) = servidor_multi_shot(respostas);
        let agente = agente_teste();
        enviar_lote(&agente, &url, &["Mensagem".to_string()]);
        let corpos = handle.join().unwrap();
        // Deve ter feito exatamente 2 requisições (original + retry)
        assert_eq!(corpos.len(), 2, "esperava retry após 429");
    }

    #[test]
    fn continua_mensagens_restantes_apos_429() {
        // msg1: 204; msg2: 429 → retry → 204; msg3: 204
        // Total de requisições ao servidor: 4 (msg1, msg2-429, msg2-retry, msg3)
        let respostas = vec![
            "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_string(),
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n"
                .to_string(),
            "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_string(),
            "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_string(),
        ];
        let (url, handle) = servidor_multi_shot(respostas);
        let agente = agente_teste();
        let msgs = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        enviar_lote(&agente, &url, &msgs);
        let corpos = handle.join().unwrap();
        assert_eq!(corpos.len(), 4, "esperava retry + msgs restantes entregues");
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

    #[test]
    fn escapa_markdown_do_discord() {
        assert_eq!(escapar_markdown("**bold**"), r"\*\*bold\*\*");
        assert_eq!(escapar_markdown("[link](url)"), r"\[link\]\(url\)");
        assert_eq!(escapar_markdown("normal"), "normal");
        assert_eq!(escapar_markdown("a_b_c"), r"a\_b\_c");
    }

    #[test]
    fn formatar_mensagem_mantem_link_inteiro() {
        // Link com 300 codepoints não deve ser truncado
        let link = "https://t.me/".to_string() + &"x".repeat(287);
        assert_eq!(link.chars().count(), 300);
        let msg = formatar_mensagem("Produto", None, None, "motivo", &link);
        assert!(msg.ends_with(&link), "link deve aparecer íntegro no fim da mensagem");
        assert!(msg.chars().count() <= LIMITE_CONTENT);
    }
}
