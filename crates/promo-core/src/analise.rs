//! Análise determinística de um texto de oferta (post de canal, mensagem, página).

use crate::cupom::{InfoCupom, extrair_cupom};
use crate::loja::{Loja, id_produto};
use crate::preco::{PrecoTexto, extrair_precos};

#[derive(Debug, Clone)]
pub struct Analise {
    pub titulo: String,
    pub precos: PrecoTexto,
    pub cupom: InfoCupom,
    pub loja: Option<Loja>,
    pub ids_produto: Vec<String>,
}

impl Analise {
    pub fn de(texto: &str, links: &[String]) -> Self {
        let loja = links.iter().find_map(|l| Loja::de_url(l)).or_else(|| Loja::de_texto(texto));
        let mut ids: Vec<String> = links.iter().filter_map(|l| id_produto(l)).collect();
        ids.dedup();
        let precos = extrair_precos(texto);
        let mut cupom = extrair_cupom(texto);
        // Post só do cupom, com um código: o valor do post inteiro é o dele. Em oferta de
        // produto não, porque "35% OFF" ali costuma ser o desconto do produto.
        let do_post = cupom.como_detalhe();
        if precos.preco.is_none()
            && let [d] = cupom.detalhes.as_mut_slice()
        {
            d.completar(&do_post);
        }
        Analise { titulo: titulo(texto), precos, cupom, loja, ids_produto: ids }
    }

    /// Post de um produto com preço (o cupom, se houver, vem junto da oferta).
    pub fn eh_oferta_de_produto(&self) -> bool {
        self.precos.preco.is_some()
    }
}

/// Primeira linha que parece título (pula emoji solto, preço, "cupom", link).
pub fn titulo(texto: &str) -> String {
    let limpa = |l: &str| -> String {
        let s: String = l
            .chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace() || ",.-/+()%$:!|&'\"".contains(*c))
            .collect();
        s.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(['|', '-', ':', ' ']).to_string()
    };
    let linhas: Vec<String> = texto
        .lines()
        .filter(|l| !l.contains("http"))
        .map(limpa)
        .filter(|l| l.chars().filter(|c| c.is_alphabetic()).count() >= 4)
        .collect();
    let comeca = |l: &str, p: &[&str]| {
        let low = l.to_lowercase();
        p.iter().any(|x| low.starts_with(x))
    };
    let escolhida = linhas
        .iter()
        .find(|l| !comeca(l, &["de r$", "por r$", "r$", "use o cupom", "compre", "link", "confira", "teste", "resgate"]))
        .or(linhas.first())
        .cloned()
        .unwrap_or_default();
    escolhida.chars().take(140).collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn titulo_de_posts_reais() {
        assert_eq!(titulo("🔥\nGeladeira Side by Side LG 635L Inox\n| De\nR$8.420,00"), "Geladeira Side by Side LG 635L Inox");
        assert_eq!(titulo("🔥\nCupom Magalu: 10% OFF em compras até R$ 1.000\n☝️\nUse o Cupom:"), "Cupom Magalu: 10% OFF em compras até R$ 1.000");
        assert_eq!(titulo(""), "");
    }

    #[test]
    fn analise_completa() {
        let a = Analise::de(
            "Barra de Porta Domyos\nDe R$ 299,99 por R$ 229,90\nUse o cupom BARRA10",
            &["https://www.decathlon.com.br/barra/p".into()],
        );
        assert_eq!(a.loja, Some(Loja::Decathlon));
        assert_eq!(a.precos.preco.map(|c| c.0), Some(22990));
        assert_eq!(a.cupom.codigos, ["BARRA10"]);
        assert_eq!(a.titulo, "Barra de Porta Domyos");
    }
}
