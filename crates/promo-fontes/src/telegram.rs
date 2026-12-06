//! Canal PÚBLICO do Telegram pela prévia web `https://t.me/s/<canal>`.
//! HTTP simples, sem login, sem API, sem conta: só leitura do que já é público.

use crate::http::{Cliente, ErroHttp};
use chrono::{DateTime, Utc};
use scraper::{ElementRef, Html, Node, Selector};
use std::fmt;
use std::sync::LazyLock;

/// Nome de canal público validado (`focandoeletro`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Canal(String);

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ErroCanal {
    #[error("{0:?} não é um canal público do Telegram (use t.me/nome ou @nome)")]
    Invalido(String),
}

impl Canal {
    /// Aceita `canal`, `@canal`, `t.me/canal`, `https://t.me/s/canal`. Recusa convite (`t.me/+x`,
    /// `joinchat`), que é grupo privado e não tem prévia.
    pub fn parse(valor: &str) -> Result<Self, ErroCanal> {
        let bruto = valor.trim();
        let erro = || ErroCanal::Invalido(bruto.to_string());
        let nome = if let Some(n) = bruto.strip_prefix('@') {
            n
        } else if bruto.contains('/') || bruto.contains('.') {
            let sem_esquema = bruto.trim_start_matches("https://").trim_start_matches("http://");
            let (host, caminho) = sem_esquema.split_once('/').ok_or_else(erro)?;
            let host = host.trim_start_matches("www.").to_ascii_lowercase();
            if host != "t.me" && host != "telegram.me" {
                return Err(erro());
            }
            let mut partes = caminho.split(['/', '?', '#']).filter(|p| !p.is_empty());
            match partes.next() {
                Some("s") => partes.next().ok_or_else(erro)?,
                Some(p) => p,
                None => return Err(erro()),
            }
        } else {
            bruto
        };
        let valido = (4..=32).contains(&nome.len())
            && nome.starts_with(|c: char| c.is_ascii_alphabetic())
            && nome.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && nome != "joinchat";
        if valido { Ok(Canal(nome.to_string())) } else { Err(erro()) }
    }

    pub fn nome(&self) -> &str {
        &self.0
    }

    pub fn url_previa(&self) -> String {
        format!("https://t.me/s/{}", self.0)
    }

    /// Página anterior da prévia: os posts antes do número `antes`.
    pub fn url_previa_antes(&self, antes: i64) -> String {
        format!("https://t.me/s/{}?before={antes}", self.0)
    }
}

impl fmt::Display for Canal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostTelegram {
    /// Nome do canal como a página mostra (pode diferir do digitado: cuponomia → cuponsoferta).
    pub canal_pagina: String,
    /// Número do post no canal (cresce a cada post).
    pub num: i64,
    pub url: String,
    pub data: Option<DateTime<Utc>>,
    pub texto: String,
    /// Links http(s) do post, na ordem, sem Telegram/redes sociais/convite de grupo.
    pub links: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ErroTelegram {
    #[error(transparent)]
    Http(#[from] ErroHttp),
    #[error("canal sem prévia pública (privado, inexistente ou prévia desligada)")]
    SemPrevia,
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("seletor fixo válido")
}

static MENSAGEM: LazyLock<Selector> = LazyLock::new(|| sel("div.tgme_widget_message[data-post]"));
static TEXTO: LazyLock<Selector> = LazyLock::new(|| sel("div.tgme_widget_message_text.js-message_text"));
static DATA: LazyLock<Selector> = LazyLock::new(|| sel("time[datetime]"));
static LINKS: LazyLock<Selector> = LazyLock::new(|| sel("a[href]"));

/// Hosts que nunca são a oferta.
const HOSTS_FORA: &[&str] = &[
    "t.me", "telegram.me", "telegram.org", "chat.whatsapp.com", "wa.me", "whatsapp.com", "instagram.com",
    "facebook.com", "fb.me", "youtube.com", "youtu.be", "tiktok.com", "twitter.com", "x.com", "linktr.ee",
    "discord.gg",
];

fn link_de_oferta(href: &str) -> bool {
    let Some(resto) = href.strip_prefix("https://").or_else(|| href.strip_prefix("http://")) else {
        return false;
    };
    let host = resto.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase();
    let host = host.trim_start_matches("www.");
    !host.is_empty() && !HOSTS_FORA.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

/// Posts da página de prévia, do mais antigo para o mais novo.
pub fn ler_previa(html: &str) -> Vec<PostTelegram> {
    let doc = Html::parse_document(html);
    let mut canal_pagina: Option<String> = None;
    let mut posts = Vec::new();
    for m in doc.select(&MENSAGEM) {
        let Some((canal, num)) = m.value().attr("data-post").and_then(|p| p.rsplit_once('/')) else {
            continue;
        };
        let Ok(num) = num.parse::<i64>() else { continue };
        let canal_pag = canal_pagina.get_or_insert_with(|| canal.to_ascii_lowercase());
        if canal.to_ascii_lowercase() != *canal_pag || num <= 0 {
            continue; // post de outro canal no meio da página
        }
        let texto = m.select(&TEXTO).next().map(texto_do_post).unwrap_or_default();
        if texto.is_empty() {
            continue; // foto sem legenda, enquete, serviço
        }
        let data = m
            .select(&DATA)
            .next()
            .and_then(|t| t.value().attr("datetime"))
            .and_then(|d| DateTime::parse_from_rfc3339(d).ok())
            .map(|d| d.with_timezone(&Utc));
        let mut links: Vec<String> = Vec::new();
        for a in m.select(&LINKS) {
            if let Some(h) = a.value().attr("href").map(str::trim)
                && link_de_oferta(h)
                && !links.iter().any(|l| l == h)
            {
                links.push(h.to_string());
            }
        }
        posts.push(PostTelegram {
            url: format!("https://t.me/{canal}/{num}"),
            canal_pagina: canal.to_string(),
            num,
            data,
            texto,
            links,
        });
    }
    posts.sort_by_key(|p| p.num);
    posts
}

/// Texto do post: `<br>` vira quebra de linha, espaços repetidos somem.
fn texto_do_post(el: ElementRef) -> String {
    let mut bruto = String::new();
    for no in el.descendants() {
        match no.value() {
            Node::Text(t) => bruto.push_str(t),
            Node::Element(e) if e.name() == "br" => bruto.push('\n'),
            _ => {}
        }
    }
    let linhas: Vec<String> = bruto
        .split('\n')
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    let mut out = linhas.join("\n");
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out.trim().to_string()
}

/// Até onde voltar na prévia de um canal.
#[derive(Debug, Clone, Copy)]
pub struct Recuperacao {
    /// Último post já lido: para quando a página chega nele.
    pub cursor: Option<i64>,
    /// Post mais antigo que isto não interessa: para aí.
    pub limite: DateTime<Utc>,
    pub max_paginas: usize,
    pub pausa: std::time::Duration,
}

/// O que a leitura de um canal trouxe.
#[derive(Debug, Clone, Default)]
pub struct Leitura {
    pub posts: Vec<PostTelegram>,
    pub paginas: usize,
    /// Parou antes de chegar no cursor (limite de páginas, de tempo ou erro numa página
    /// antiga): posts entre o cursor e o mais antigo lido ficaram de fora.
    pub lacuna: bool,
    /// Erro numa página antiga (as novas foram lidas).
    pub erro_parcial: Option<String>,
}

/// Precisa de mais uma página? Devolve o número para `?before=`.
/// Só com cursor (primeira leitura olha só a página atual) e enquanto o post mais antigo
/// lido for posterior ao cursor e estiver dentro do limite de tempo.
pub fn proxima_pagina(posts: &[PostTelegram], cursor: Option<i64>, limite: DateTime<Utc>) -> Option<i64> {
    let c = cursor?;
    let mais_antigo = posts.iter().min_by_key(|p| p.num)?;
    let falta = mais_antigo.num > c + 1;
    let dentro = mais_antigo.data.is_none_or(|d| d >= limite);
    (falta && dentro).then_some(mais_antigo.num)
}

/// Lê a página atual e, se o app ficou fora do ar, volta página a página até o cursor
/// (ou até o limite de tempo/páginas). Posts em ordem crescente, sem repetição.
pub fn ler_canal_recuperando(cliente: &Cliente, canal: &Canal, r: Recuperacao) -> Result<Leitura, ErroTelegram> {
    let mut leitura = Leitura { posts: ler_canal(cliente, canal)?, paginas: 1, ..Default::default() };
    while let Some(antes) = proxima_pagina(&leitura.posts, r.cursor, r.limite) {
        if leitura.paginas >= r.max_paginas {
            leitura.lacuna = true;
            break;
        }
        std::thread::sleep(r.pausa);
        let pagina = match cliente.get_texto(&canal.url_previa_antes(antes)) {
            Ok(html) => ler_previa(&html),
            Err(e) => {
                leitura.lacuna = true;
                leitura.erro_parcial = Some(e.to_string());
                break;
            }
        };
        leitura.paginas += 1;
        let antes_len = leitura.posts.len();
        for p in pagina.into_iter().filter(|p| p.num < antes) {
            leitura.posts.push(p);
        }
        if leitura.posts.len() == antes_len {
            break; // página vazia: começo do canal (ou só mídia sem texto)
        }
    }
    leitura.posts.sort_by_key(|p| p.num);
    leitura.posts.dedup_by_key(|p| p.num);
    Ok(leitura)
}

/// Baixa e lê a prévia de um canal.
pub fn ler_canal(cliente: &Cliente, canal: &Canal) -> Result<Vec<PostTelegram>, ErroTelegram> {
    let html = cliente.get_texto(&canal.url_previa())?;
    let posts = ler_previa(&html);
    if posts.is_empty() {
        return Err(ErroTelegram::SemPrevia);
    }
    Ok(posts)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn canal_aceita_formatos() {
        for v in ["focandoeletro", "@focandoeletro", "t.me/focandoeletro", "https://t.me/s/focandoeletro", "https://telegram.me/focandoeletro/123"] {
            assert_eq!(Canal::parse(v).unwrap().nome(), "focandoeletro", "{v}");
        }
        for v in ["t.me/+AbCdEf", "https://t.me/joinchat/xyz", "abc", "https://evil.com/canal", "1canal", "can al"] {
            assert!(Canal::parse(v).is_err(), "{v}");
        }
    }

    #[test]
    fn links_de_oferta() {
        assert!(link_de_oferta("https://meli.la/1Et9gN1"));
        assert!(!link_de_oferta("https://t.me/focandoeletro/1"));
        assert!(!link_de_oferta("https://chat.whatsapp.com/abc"));
        assert!(!link_de_oferta("tg://resolve"));
    }

    fn post(num: i64, horas_atras: i64) -> PostTelegram {
        let agora = DateTime::parse_from_rfc3339("2026-12-06T12:00:00Z").unwrap().with_timezone(&Utc);
        PostTelegram {
            canal_pagina: "c".into(),
            num,
            url: String::new(),
            data: Some(agora - chrono::Duration::hours(horas_atras)),
            texto: "x".into(),
            links: vec![],
        }
    }

    #[test]
    fn quando_voltar_mais_uma_pagina() {
        let limite = DateTime::parse_from_rfc3339("2026-12-03T12:00:00Z").unwrap().with_timezone(&Utc); // 72h antes da página
        let pagina = vec![post(120, 30), post(121, 20), post(140, 1)];
        // sem cursor (primeira leitura): só a página atual
        assert_eq!(proxima_pagina(&pagina, None, limite), None);
        // cursor alcançado: para
        assert_eq!(proxima_pagina(&pagina, Some(119), limite), None);
        assert_eq!(proxima_pagina(&pagina, Some(125), limite), None);
        // falta do 101 ao 119: pede antes do 120
        assert_eq!(proxima_pagina(&pagina, Some(100), limite), Some(120));
        // falta, mas o mais antigo lido já passou do limite de tempo
        let velha = vec![post(120, 80), post(140, 1)];
        assert_eq!(proxima_pagina(&velha, Some(100), limite), None);
        assert_eq!(proxima_pagina(&[], Some(100), limite), None);
    }

    #[test]
    fn html_sintetico() {
        let html = r#"<div class="tgme_widget_message" data-post="canal/10">
            <div class="tgme_widget_message_text js-message_text">Barra <b>Domyos</b><br>De R&#036; 299 por R&#036; 229<br/><a href="https://meli.la/x">link</a></div>
            <a href="https://t.me/canal/10"><time datetime="2026-12-04T15:02:00+00:00"></time></a></div>
            <div class="tgme_widget_message" data-post="outro/99"><div class="tgme_widget_message_text js-message_text">intruso</div></div>
            <div class="tgme_widget_message" data-post="canal/9"><div class="tgme_widget_message_text js-message_text">  antes  </div></div>
            <div class="tgme_widget_message" data-post="canal/11"></div>"#;
        let posts = ler_previa(html);
        assert_eq!(posts.iter().map(|p| p.num).collect::<Vec<_>>(), [9, 10]);
        let p = &posts[1];
        assert_eq!(p.texto, "Barra Domyos\nDe R$ 299 por R$ 229\nlink");
        assert_eq!(p.links, ["https://meli.la/x"]);
        assert_eq!(p.url, "https://t.me/canal/10");
        assert_eq!(p.data.unwrap().to_rfc3339(), "2026-12-04T15:02:00+00:00");
    }
}
