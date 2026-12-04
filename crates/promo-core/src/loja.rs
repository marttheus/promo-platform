//! Loja de uma oferta (pelo link ou pelo texto) e id do produto na loja (ASIN, MLB...).

use crate::texto::para_busca;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Loja {
    Amazon,
    MercadoLivre,
    Shopee,
    AliExpress,
    Magalu,
    Kabum,
    CasasBahia,
    Americanas,
    Carrefour,
    FastShop,
    Decathlon,
    Netshoes,
    Centauro,
    Nike,
}

impl Loja {
    pub const TODAS: [Loja; 14] = [
        Loja::Amazon,
        Loja::MercadoLivre,
        Loja::Shopee,
        Loja::AliExpress,
        Loja::Magalu,
        Loja::Kabum,
        Loja::CasasBahia,
        Loja::Americanas,
        Loja::Carrefour,
        Loja::FastShop,
        Loja::Decathlon,
        Loja::Netshoes,
        Loja::Centauro,
        Loja::Nike,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Loja::Amazon => "amazon",
            Loja::MercadoLivre => "mercadolivre",
            Loja::Shopee => "shopee",
            Loja::AliExpress => "aliexpress",
            Loja::Magalu => "magalu",
            Loja::Kabum => "kabum",
            Loja::CasasBahia => "casasbahia",
            Loja::Americanas => "americanas",
            Loja::Carrefour => "carrefour",
            Loja::FastShop => "fastshop",
            Loja::Decathlon => "decathlon",
            Loja::Netshoes => "netshoes",
            Loja::Centauro => "centauro",
            Loja::Nike => "nike",
        }
    }

    pub fn nome(self) -> &'static str {
        match self {
            Loja::Amazon => "Amazon",
            Loja::MercadoLivre => "Mercado Livre",
            Loja::Shopee => "Shopee",
            Loja::AliExpress => "AliExpress",
            Loja::Magalu => "Magalu",
            Loja::Kabum => "KaBuM!",
            Loja::CasasBahia => "Casas Bahia",
            Loja::Americanas => "Americanas",
            Loja::Carrefour => "Carrefour",
            Loja::FastShop => "Fast Shop",
            Loja::Decathlon => "Decathlon",
            Loja::Netshoes => "Netshoes",
            Loja::Centauro => "Centauro",
            Loja::Nike => "Nike",
        }
    }

    pub fn de_slug(s: &str) -> Option<Loja> {
        Loja::TODAS.into_iter().find(|l| l.slug() == s)
    }

    /// Pelo host do link (inclui encurtadores oficiais das lojas).
    pub fn de_url(url: &str) -> Option<Loja> {
        let host = url::host(url)?;
        let tem = |sufixos: &[&str]| sufixos.iter().any(|s| host == *s || host.ends_with(&format!(".{s}")));
        Some(if tem(&["amazon.com.br", "amazon.com", "amzn.to", "amzn.com", "a.co", "link.amazon"]) {
            Loja::Amazon
        } else if tem(&["mercadolivre.com.br", "mercadolivre.com", "mercadolibre.com", "meli.la"]) {
            Loja::MercadoLivre
        } else if tem(&["shopee.com.br", "shope.ee", "shp.ee"]) {
            Loja::Shopee
        } else if tem(&["aliexpress.com", "aliexpress.us"]) {
            Loja::AliExpress
        } else if tem(&["magazineluiza.com.br", "magalu.com", "magazineluiza.onelink.me", "magalu.onelink.me"]) {
            Loja::Magalu
        } else if tem(&["kabum.com.br"]) {
            Loja::Kabum
        } else if tem(&["casasbahia.com.br"]) {
            Loja::CasasBahia
        } else if tem(&["americanas.com.br"]) {
            Loja::Americanas
        } else if tem(&["carrefour.com.br"]) {
            Loja::Carrefour
        } else if tem(&["fastshop.com.br"]) {
            Loja::FastShop
        } else if tem(&["decathlon.com.br"]) {
            Loja::Decathlon
        } else if tem(&["netshoes.com.br"]) {
            Loja::Netshoes
        } else if tem(&["centauro.com.br"]) {
            Loja::Centauro
        } else if tem(&["nike.com.br"]) {
            Loja::Nike
        } else {
            return None;
        })
    }

    /// Pelo texto ("Cupom Magalu", "Mercado Livre"): a primeira loja citada.
    pub fn de_texto(texto: &str) -> Option<Loja> {
        let t = para_busca(texto);
        let nomes: &[(&str, Loja)] = &[
            (" amazon", Loja::Amazon),
            (" mercado livre ", Loja::MercadoLivre),
            (" mercadolivre", Loja::MercadoLivre),
            (" meli ", Loja::MercadoLivre),
            (" ml ", Loja::MercadoLivre),
            (" shopee", Loja::Shopee),
            (" aliexpress", Loja::AliExpress),
            (" magalu", Loja::Magalu),
            (" magazine luiza", Loja::Magalu),
            (" kabum", Loja::Kabum),
            (" casas bahia", Loja::CasasBahia),
            (" americanas", Loja::Americanas),
            (" carrefour", Loja::Carrefour),
            (" fast shop", Loja::FastShop),
            (" fastshop", Loja::FastShop),
            (" decathlon", Loja::Decathlon),
            (" netshoes", Loja::Netshoes),
            (" centauro", Loja::Centauro),
            (" nike ", Loja::Nike),
        ];
        nomes
            .iter()
            .filter_map(|(n, l)| t.find(n).map(|pos| (pos, *l)))
            .min_by_key(|(pos, _)| *pos)
            .map(|(_, l)| l)
    }
}

impl fmt::Display for Loja {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.nome())
    }
}

static ASIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)/(?:dp|gp/product|product)/([A-Z0-9]{10})(?:[/?#]|$)").unwrap());
static MLB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(MLB)-?(\d{7,14})").unwrap());
static SHOPEE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-i\.(\d+)\.(\d+)|/product/(\d+)/(\d+)").unwrap());
static ALI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/item/(\d+)\.html").unwrap());

/// Id estável do produto na loja, para dedupe entre fontes: `amazon:B0...`, `mercadolivre:MLB123`.
pub fn id_produto(url: &str) -> Option<String> {
    match Loja::de_url(url)? {
        Loja::Amazon => ASIN.captures(url).map(|c| format!("amazon:{}", c[1].to_uppercase())),
        Loja::MercadoLivre => MLB.captures(url).map(|c| format!("mercadolivre:MLB{}", &c[2])),
        Loja::Shopee => SHOPEE.captures(url).and_then(|c| c.get(2).or(c.get(4))).map(|m| format!("shopee:{}", m.as_str())),
        Loja::AliExpress => ALI.captures(url).map(|c| format!("aliexpress:{}", &c[1])),
        _ => None,
    }
}

pub(crate) mod url {
    /// Host em minúsculas, sem `www.`, de um link http(s).
    pub fn host(url: &str) -> Option<String> {
        let resto = url.trim().strip_prefix("https://").or_else(|| url.trim().strip_prefix("http://"))?;
        let fim = resto.find(['/', '?', '#']).unwrap_or(resto.len());
        let autoridade = &resto[..fim];
        let host = autoridade.rsplit('@').next()?.split(':').next()?.to_ascii_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
        (!host.is_empty()).then_some(host)
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn loja_pelo_link() {
        assert_eq!(Loja::de_url("https://meli.la/1Et9gN1"), Some(Loja::MercadoLivre));
        assert_eq!(Loja::de_url("https://link.amazon/B00P5dToJ"), Some(Loja::Amazon));
        assert_eq!(Loja::de_url("https://s.shopee.com.br/2qWS2KMUpJ"), Some(Loja::Shopee));
        assert_eq!(Loja::de_url("https://magazineluiza.onelink.me/589508454/et1gryig"), Some(Loja::Magalu));
        assert_eq!(Loja::de_url("https://www.decathlon.com.br/barra/p"), Some(Loja::Decathlon));
        assert_eq!(Loja::de_url("https://cutt.ly/LyD3MD2k"), None);
        assert_eq!(Loja::de_url("https://notamazon.com.br.evil.com/x"), None);
    }

    #[test]
    fn loja_pelo_texto() {
        assert_eq!(Loja::de_texto("🔥 Cupom Magalu: 10% OFF"), Some(Loja::Magalu));
        assert_eq!(Loja::de_texto("SAIUU CUPOM MERCADO LIVRE!"), Some(Loja::MercadoLivre));
        assert_eq!(Loja::de_texto("Cupom KaBuM! 10% OFF"), Some(Loja::Kabum));
        assert_eq!(Loja::de_texto("nada aqui"), None);
    }

    #[test]
    fn ids() {
        assert_eq!(id_produto("https://www.amazon.com.br/Smart-TV/dp/B0D1234567?tag=x").as_deref(), Some("amazon:B0D1234567"));
        assert_eq!(id_produto("https://produto.mercadolivre.com.br/MLB-1234567890-tv").as_deref(), Some("mercadolivre:MLB1234567890"));
        assert_eq!(id_produto("https://shopee.com.br/Fone-i.123.456789").as_deref(), Some("shopee:456789"));
        assert_eq!(id_produto("https://pt.aliexpress.com/item/1005001.html").as_deref(), Some("aliexpress:1005001"));
        assert_eq!(id_produto("https://cutt.ly/x"), None);
    }
}
