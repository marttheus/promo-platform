//! Preço escrito num post/mensagem de oferta.
//!
//! Base: `preco.ts` do pega-oferta (remove parcela, frete, mínimo e cashback antes de procurar
//! preço; "De R$ X por R$ Y" tem prioridade). Correções em cima dele, vindas dos testes em
//! `docs/pega-oferta-aproveitamento.md`: valor de cupom ("R$ 50 OFF"), "R$ 40 de cashback",
//! compra mínima depois do OFF ("OFF em R$ 3000") e limites ("Limite de R$ 100").

use crate::dinheiro::Centavos;
use regex::{Captures, Regex};
use std::sync::LazyLock;

pub(crate) const NUM: &str = r"\d{1,3}(?:\.\d{3})+(?:,\d{1,2})?|\d+(?:,\d{1,2})?";

fn rx(p: &str) -> Regex {
    Regex::new(&p.replace("NUM", NUM)).expect("regex fixa válida")
}

/// "R$ 50 OFF", "R$ 40 de cashback", "R$ 200 de desconto": valor de cupom/cashback.
static VALOR_DE_DESCONTO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)R\$\s*(?:NUM)\s*(?:(?:de|em)\s+)?(?:off\b|desconto|desc\b\.?|cashback|de\s+volta|reais\s+off)|R\$\s*(?:NUM)\s+em\s+(?:R\$\s*)?(?:NUM)\b")
});

/// "OFF em R$ 3000", "desconto acima de R$ 199": mínimo de compra logo depois do desconto.
static MINIMO_DO_DESCONTO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?:off|desconto)\s*[,:\-–]?\s*(?:em\s+compras\s+(?:acima\s+)?de|nas?\s+compras\s+(?:acima\s+)?de|em|acima\s+de|a\s+partir\s+de)\s*R\$\s*(?:NUM)")
});

/// Valores que não são o preço do produto (o prefixo diz o que são).
static NAO_E_PRECO: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)(?:",
        r"\d{1,2}\s*x\s*(?:sem\s+juros\s*)?(?:de\s*)?",
        r"|parcelas?\s+(?:de\s*)?",
        r"|acima\s+de\s*",
        r"|compras?\s+(?:a\s+partir\s+)?de\s*",
        r"|(?:ao\s+)?comprar\s*",
        r"|menos\s+de\s*",
        r"|m[aá]x(?:imo)?\.?\s*:?\s*",
        r"|compras?\s+at[eé]\s*",
        r"|compra\s+m[ií]nima\s*:?\s*",
        r"|m[ií]nim[oa]\s*:?\s*(?:de\s*)?",
        r"|cashback\s*:?\s*(?:de\s*)?",
        r"|economi[az]e?\s+(?:de\s*)?",
        r"|limit(?:e|ado|ada)\s*(?:de|a|em)?\s*:?\s*",
        r"|teto\s*(?:de)?\s*:?\s*",
        r"|(?:desconto|valor)\s+m[aá]xim[oa]\s*:?\s*(?:de\s*)?",
        r")R\$\s*(?:NUM)"
    ))
});

/// Frete na mesma linha, com até 4 palavras no meio ("frete para SP R$ 15").
static FRETE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)frete[ \t]*[:=\-]?((?:[ \t]+[\p{L}\d/]+){0,4})[ \t]*[:=\-]?[ \t]*R\$\s*(?:NUM)")
});
static FRETE_GRATIS: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)\b(?:gr[aá]tis|gratuito|free|incluso|inclu[ií]do)\b"));

static DE_POR: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)\bde\s*:?\s*~?R\$\s*(NUM)~?[\s\S]{0,40}?\bpor\s*:?\s*\*?R\$\s*(NUM)")
});
pub(crate) static VALOR: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)R\$\s*(NUM)"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PrecoTexto {
    pub preco: Option<Centavos>,
    pub antigo: Option<Centavos>,
}

impl PrecoTexto {
    pub fn desconto_pct(&self) -> Option<u8> {
        match (self.preco, self.antigo) {
            (Some(p), Some(a)) if a > p && a.0 > 0 => Some((((a.0 - p.0) * 100 + a.0 / 2) / a.0) as u8),
            _ => None,
        }
    }
}

/// Texto sem os valores que não são preço (útil também para depurar).
pub fn limpar_valores_que_nao_sao_preco(texto: &str) -> String {
    let t = VALOR_DE_DESCONTO.replace_all(texto, " off ");
    let t = MINIMO_DO_DESCONTO.replace_all(&t, " ");
    let t = FRETE.replace_all(&t, |c: &Captures| {
        if FRETE_GRATIS.is_match(&c[1]) { c[0].to_string() } else { " ".to_string() }
    });
    NAO_E_PRECO.replace_all(&t, " ").into_owned()
}

pub fn extrair_precos(texto: &str) -> PrecoTexto {
    let limpo = limpar_valores_que_nao_sao_preco(texto);
    let com_antigo = |preco: Centavos, antigo: Option<Centavos>| PrecoTexto {
        preco: Some(preco),
        antigo: antigo.filter(|a| *a > preco),
    };

    if let Some(c) = DE_POR.captures(&limpo) {
        let antigo = Centavos::parse_brl(&c[1]);
        if let Some(preco) = Centavos::parse_brl(&c[2]).filter(|p| p.0 >= 100) {
            return com_antigo(preco, antigo);
        }
    }

    let mut valores: Vec<Centavos> = VALOR
        .captures_iter(&limpo)
        .filter_map(|c| Centavos::parse_brl(&c[1]))
        .filter(|v| v.0 >= 100)
        .collect();
    valores.sort();
    match valores.as_slice() {
        [] => PrecoTexto::default(),
        [p] => com_antigo(*p, None),
        [p, .., a] => {
            // menor = atual; maior = antigo só se o desconto for plausível (até 90%)
            let plausivel = p.0 * 10 >= a.0;
            com_antigo(*p, plausivel.then_some(*a))
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn p(t: &str) -> (Option<i64>, Option<i64>) {
        let r = extrair_precos(t);
        (r.preco.map(|c| c.0), r.antigo.map(|c| c.0))
    }

    #[test]
    fn casos_que_quebravam_python_e_pega_oferta() {
        assert_eq!(p("Barra Domyos Corength R$ 50 OFF acima de R$ 199"), (None, None));
        assert_eq!(p("Barra Domyos por 10x de R$ 25,00"), (None, None));
        assert_eq!(p("Barra Domyos De R$ 299,99 por R$ 239,90 no Pix"), (Some(23990), Some(29999)));
        assert_eq!(p("Barra Domyos R$ 239,90 + frete R$ 19,90"), (Some(23990), None));
        assert_eq!(p("Barra Domyos R$ 279 com R$ 40 de cashback"), (Some(27900), None));
    }

    #[test]
    fn posts_reais_do_telegram() {
        let geladeira = "Geladeira Side by Side LG 635L\n| De\nR$8.420,00\nPor\nR$ 6.736,00\n(no Pix)\n☝️\nUse o Cupom:\nLGBFREF15\n🚛\nFrete Grátis\n(Consultar CEP)\n✅\nOu\n12x de R$ 596,42\nno cartão";
        assert_eq!(p(geladeira), (Some(673600), Some(842000)));
        let bota = "Bota De Compressão Pneumática F10 Pro\nDe R$ 4.190 por R$ 1.999 em 10x\nAplique o\nCupom de R$ 200 OFF no Anúncio";
        assert_eq!(p(bota), (Some(199900), Some(419000)));
        let bota2 = "😵\nDe: R$ 4.190\n🤑\nPor: R$ 1.999 em até 10x sem juros\n🎟️\nCUPOM: Aplicar cupom de 5% no anúncio + ACHADINHO ou R$ 200 OFF no Anúncio";
        assert_eq!(p(bota2), (Some(199900), Some(419000)));
        let ventilador = "Ventilador de Mesa Prime Air Maxx Force 6 pás 60W AVTE01\n🔥\nR$ 76,00\nPix\n1º Resgate Cupom aqui\n:\n20% OFF acima de R$40 Limite de R$30";
        assert_eq!(p(ventilador), (Some(7600), None));
    }

    #[test]
    fn so_cupom_nao_tem_preco() {
        assert_eq!(p("Cupom Mercado Livre: R$ 250 OFF acima de R$ 1.399"), (None, None));
        assert_eq!(p("🏷\nR$350 OFF em R$3000 -\nINFLU350BLACK"), (None, None));
        assert_eq!(p("40% OFF em R$ 119, Limite de R$ 100 OFF:\nNDCNHS78"), (None, None));
        assert_eq!(p("Cupom Magalu: 10% OFF em compras até R$ 1.000"), (None, None));
        assert_eq!(p("15% OFF\nCompra mínima: R$ 149,00 | Desconto máximo: R$ 60,00"), (None, None));
        assert_eq!(p("12% OFF  acima de R$ 599 (Limite: R$ 300)"), (None, None));
    }

    #[test]
    fn mais_casos_reais() {
        assert_eq!(p("POR MENOS DE R$2400
Tv Philco 58 Polegadas
R$ 2.311"), (Some(231100), None));
        assert_eq!(p("15% OFF, Limitado a R$70: MELIMAIS274G
R$150 OFF em 1199: MELIQDA
R$50 em 399: MELIY02"), (None, None));
        assert_eq!(p("25% OFF máx R$500 (Eletrônicos) 25IMPERDIVEL"), (None, None));
        assert_eq!(p("Economize 50% ao comprar R$ 1 dos itens selecionados"), (None, None));
    }

    #[test]
    fn frete_gratis_por_e_o_preco() {
        assert_eq!(p("Frete grátis por R$ 99"), (Some(9900), None));
        assert_eq!(p("frete para SP R$ 15\nKit R$ 199"), (Some(19900), None));
    }

    #[test]
    fn diferenca_implausivel_nao_vira_preco_antigo() {
        assert_eq!(p("Cabo R$ 10 e TV R$ 4.000"), (Some(1000), None));
    }

    #[test]
    fn desconto() {
        let r = extrair_precos("De R$ 100 por R$ 79,90");
        assert_eq!(r.desconto_pct(), Some(20));
    }
}
