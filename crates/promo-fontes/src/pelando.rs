//! Busca no Pelando (pelando.com.br/busca/<termo>): ofertas publicadas pela comunidade,
//! de todas as lojas (Amazon, Mercado Livre, Magalu, KaBuM...). É a forma legítima de
//! "buscar nos marketplaces": o robots.txt do Pelando permite /busca, enquanto Zoom,
//! Buscapé, Promobit e Carrefour proíbem robôs na busca e Magalu/ML/Amazon só por API oficial.

use crate::http::{Cliente, ErroHttp};
use promo_core::Centavos;
use scraper::{ElementRef, Html, Selector};
use std::sync::LazyLock;

pub const BASE: &str = "https://www.pelando.com.br";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfertaPelando {
    pub id: String,
    pub titulo: String,
    pub url: String,
    pub preco: Option<Centavos>,
    /// Texto do selo quando não é preço (ex.: "-30%", "Grátis").
    pub selo: String,
    pub loja: Option<String>,
    /// Idade da publicação em minutos, quando o card diz ("55 min", "3 h", "2 d").
    pub idade_min: Option<i64>,
    pub ativa: bool,
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("seletor fixo válido")
}

static CARD: LazyLock<Selector> = LazyLock::new(|| sel(r#"div[class*="_deal-card_"]"#));
static TITULO: LazyLock<Selector> = LazyLock::new(|| sel("h3 a[data-deal-id]"));
static SELO: LazyLock<Selector> = LazyLock::new(|| sel(r#"[class*="deal-card-stamp"]"#));
static LOJA: LazyLock<Selector> = LazyLock::new(|| sel(r#"[class*="deal-card-store"] a"#));
static IDADE: LazyLock<Selector> = LazyLock::new(|| sel(r#"[class*="_timestamp_"]"#));

fn texto(e: ElementRef) -> String {
    e.text().collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "55 min" → 55, "3 h" → 180, "2 dias" → 2880, "ontem" → 1440, "agora" → 0; outra coisa → None.
pub fn idade_em_minutos(s: &str) -> Option<i64> {
    let s = s.trim().to_lowercase();
    if s.starts_with("agora") {
        return Some(0);
    }
    if s.starts_with("ontem") {
        return Some(60 * 24);
    }
    let (n, unidade) = s.split_once(' ')?;
    let n: i64 = n.parse().ok()?;
    let mult = match unidade.trim() {
        u if u.starts_with("min") => 1,
        u if u.starts_with('h') => 60,
        u if u.starts_with('d') => 60 * 24,
        u if u.starts_with("sem") => 60 * 24 * 7,
        u if u.starts_with("m") => 60 * 24 * 30,
        _ => return None,
    };
    Some(n * mult)
}

fn preco_do_selo(selo: &str) -> Option<Centavos> {
    let resto = selo.trim().strip_prefix("R$")?.trim();
    Centavos::parse_brl(resto).filter(|c| c.0 >= 100)
}

/// Lê os cards de uma página de busca. Card sem título/id é ignorado.
pub fn ler_busca(html: &str) -> Vec<OfertaPelando> {
    let doc = Html::parse_document(html);
    let mut vistos = std::collections::HashSet::new();
    doc.select(&CARD)
        .filter_map(|card| {
            let t = card.select(&TITULO).next()?;
            let id = t.value().attr("data-deal-id")?.to_string();
            if !vistos.insert(id.clone()) {
                return None;
            }
            let href = t.value().attr("href")?;
            let url = if href.starts_with('/') { format!("{BASE}{href}") } else { href.to_string() };
            if !url.starts_with(BASE) {
                return None;
            }
            let selo = card.select(&SELO).next().map(texto).unwrap_or_default().replace("R$ ", "R$");
            Some(OfertaPelando {
                titulo: texto(t),
                preco: preco_do_selo(&selo),
                selo,
                loja: card.select(&LOJA).next().map(texto).filter(|l| !l.is_empty()),
                idade_min: card.select(&IDADE).next().and_then(|e| idade_em_minutos(&texto(e))),
                ativa: t.value().attr("data-inactive") != Some("true"),
                id,
                url,
            })
        })
        .collect()
}

/// Codifica o termo para o caminho /busca/<termo>.
pub fn url_busca(termo: &str) -> String {
    let mut out = String::new();
    for b in termo.trim().to_lowercase().bytes() {
        match b {
            b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    format!("{BASE}/busca/{out}")
}

pub fn buscar(cliente: &Cliente, termo: &str) -> Result<Vec<OfertaPelando>, ErroHttp> {
    Ok(ler_busca(&cliente.get_texto(&url_busca(termo))?))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn idades() {
        assert_eq!(idade_em_minutos("55 min"), Some(55));
        assert_eq!(idade_em_minutos("3 h"), Some(180));
        assert_eq!(idade_em_minutos("2 d"), Some(2880));
        assert_eq!(idade_em_minutos("agora"), Some(0));
        assert_eq!(idade_em_minutos("ontem"), Some(1440));
        assert_eq!(idade_em_minutos("7 dias"), Some(10080));
        assert_eq!(idade_em_minutos("12 nov"), None);
    }

    #[test]
    fn precos_do_selo() {
        assert_eq!(preco_do_selo("R$227"), Some(Centavos(22700)));
        assert_eq!(preco_do_selo("R$1.299,90"), Some(Centavos(129990)));
        assert_eq!(preco_do_selo("-30%"), None);
        assert_eq!(preco_do_selo("Grátis"), None);
    }

    #[test]
    fn url_codifica_espacos_e_acentos() {
        assert_eq!(url_busca("Air Fryer"), "https://www.pelando.com.br/busca/air%20fryer");
        assert_eq!(url_busca("café"), "https://www.pelando.com.br/busca/caf%C3%A9");
    }
}
