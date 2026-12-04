//! Cupom anunciado num post: códigos, valor, mínimo, teto, horário marcado.
//!
//! Junta o que funcionava no `tg_scan.py` (código sozinho na linha) com a validação do
//! pega-oferta (`pareceCodigoCupom`) e corrige os falsos positivos vistos ao vivo em 04/12:
//! `MAGALU`, `MERCADO`, `APPNATALINO` (pedaço de `CUPOMAPPNATALINO`) e `AVTE01` (modelo do produto).

use crate::dinheiro::Centavos;
use crate::preco::NUM;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::LazyLock;

fn rx(p: &str) -> Regex {
    Regex::new(&p.replace("NUM", NUM)).expect("regex fixa válida")
}

static URL: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)https?://\S+"));
static MENCIONA: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)\b(?:cupo(?:m|ns)|c[oó]digo|coupon)\b"));
/// Código logo depois de "cupom:", "código", "use o cupom" (o código mantém a caixa original).
static APOS_PALAVRA: LazyLock<Regex> = LazyLock::new(|| {
    rx(r#"(?i:\b(?:cupom|c[oó]digo|code)\b)\s*[:\-–—]?\s*[`"'*]?([A-Za-z0-9_\-]{4,22})\b"#)
});
/// Código sozinho numa linha (como os canais costumam postar), aceitando emoji em volta (`🎟️ VFMELI`).
static SOZINHO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r#"(?m)^[^\p{L}\p{N}\n]*?[`*"']?([A-Z0-9][A-Z0-9_\-]{3,21})[`*"']?[^\p{L}\p{N}\n]*$"#)
});
/// Código solto (letras + número) — só vale na mesma linha que fala de cupom.
static SOLTO: LazyLock<Regex> =
    LazyLock::new(|| rx(r"\b([A-Z]{2,}[A-Z0-9]*\d[A-Z0-9]*|\d+[A-Z]{3,}[A-Z0-9]*)\b"));
/// Linha de cupom: fala de OFF/%/desconto/valor (só nelas vale procurar código no início/fim).
static LINHA_DE_DESCONTO: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)\boff\b|%|desconto|R\$\s*\d"));
/// "MELIQJ - R$ 100 OFF acima de R$ 999" (código no começo da linha).
static INICIO_DE_LINHA: LazyLock<Regex> =
    LazyLock::new(|| rx(r"^[^\p{L}\p{N}]*([A-Z0-9][A-Z0-9_\-]{3,21})[ \t]*[-–—:][ \t]"));
/// "Limite de R$ 50 OFF: VFMELI", "máx R$500 (Eletrônicos) 25IMPERDIVEL" (código no fim da linha).
static FIM_DE_LINHA: LazyLock<Regex> =
    LazyLock::new(|| rx(r#"[ \t:)][ \t]*[`*"']?([A-Z0-9][A-Z0-9_\-]{3,21})[`*"']?[ \t]*[.!]?[ \t]*$"#));
static UNIDADE: LazyLock<Regex> = LazyLock::new(|| rx(r"^\d+(?:[A-Z]{1,3})$"));

static OFF_REAIS: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)R\$\s*(NUM)\s*(?:de\s+)?(?:off\b|desconto|desc\b|reais\s+off)")
});
static OFF_PCT: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)(\d{1,2})\s*%\s*(?:de\s+)?(?:off\b|desconto|desc\b)"));
static TETO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?:limit(?:e|ado|ada)\s*(?:de|a|em)?|teto\s*(?:de)?|desconto\s+m[aá]ximo|m[aá]ximo\s+de)\s*:?\s*R\$\s*(NUM)")
});
static MINIMO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?:acima\s+de|compras?\s+(?:a\s+partir\s+)?de|compra\s+m[ií]nima\s*:?|m[ií]nimo\s*(?:de)?\s*:?|(?:off|desconto)\s+em)\s*R\$\s*(NUM)")
});
static HORARIO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?:\b(?:[àa]s|a\s+partir\s+d[ae]s?|liberad[oa]s?|libera|hoje|amanh[aã])\s+(?:[01]?\d|2[0-3])\s*(?:h|:)\s*[0-5]?\d?\b)|meia[- ]noite|\b(?:[01]?\d|2[0-3]):[0-5]\d\b")
});
static CARTAO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)cart[aã]o\s+(mercado\s*pago|mp\b|nubank|inter\b|ita[uú]|santander|bradesco|caixa|c6|picpay|elo\b|visa|mastercard)")
});

/// Palavras em maiúsculas que aparecem nos posts e nunca são o código.
const NAO_E_CODIGO: &[&str] = &[
    // pega-oferta
    "DE", "DO", "DA", "POR", "PARA", "COM", "LINK", "LOJA", "OFERTA", "GRATIS", "ABAIXO", "ACIMA", "AQUI",
    "AGORA", "HOJE", "NO", "NA", "EXCLUSIVO", "EXCLUSIVA", "PROMOCIONAL", "DESCONTO", "DISPONIVEL", "VALIDO",
    "ATIVO", "APLICADO", "AUTOMATICO", "CARRINHO", "SITE", "APP", "PAGINA", "PRODUTO", "FRETE", "CUPOM",
    "CUPONS", "CODIGO", "NOVO", "NOVA", "SECRETO", "SECRETA", "ESPECIAL", "MELI", "SHOPEE", "AMAZON",
    // tg_scan.py
    "PIX", "HTTP", "HTTPS", "OFF", "BLACK", "FRIDAY", "PROMO",
    // lojas e meios de pagamento
    "MAGALU", "MAGAZINE", "LUIZA", "MERCADO", "LIVRE", "MERCADOLIVRE", "KABUM", "ALIEXPRESS", "AMERICANAS",
    "CASAS", "BAHIA", "CARREFOUR", "FAST", "SHOP", "FASTSHOP", "NETSHOES", "CENTAURO", "DECATHLON", "NIKE",
    "ADIDAS", "SAMSUNG", "APPLE", "XIAOMI", "TEMU", "SHEIN", "NUBANK", "INTER", "VISA", "MASTERCARD", "ELO",
    "PICPAY", "CARTAO", "PAGO", "PRIME", "FULL", "VIP",
    // chamadas comuns dos canais
    "OFERTAS", "PROMOCAO", "PROMOCOES", "URGENTE", "CORRE", "CORRA", "ATENCAO", "NOVIDADE", "BAIXOU", "BUG",
    "ERRO", "IMPERDIVEL", "SAIU", "SAIUU", "ACABOU", "VOLTOU", "ESGOTADO", "ESGOTA", "RAPIDO", "LIMITADO",
    "RELAMPAGO", "FLASH", "CYBER", "MONDAY", "NATAL", "TESTE", "LISTA", "CONFIRA", "RESGATE", "RESGATAR",
    "CLIQUE", "ATIVE", "COMPRE", "ANUNCIO", "PATROCINADO", "PARCEIRO", "SELECIONADOS", "PRODUTOS",
    "PARTICIPANTES", "TODO", "TODOS", "SOMENTE", "APENAS", "VALE", "USE", "EVENTO", "ACHADINHO", "ACHADINHOS",
];

static PROIBIDAS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| NAO_E_CODIGO.iter().copied().collect());

/// O texto tem cara de código de cupom? Exige caixa alta (como os canais escrevem).
pub fn parece_codigo(c: &str) -> bool {
    (4..=22).contains(&c.len())
        && c.chars().all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_' || ch == '-')
        && c.chars().any(|ch| ch.is_ascii_uppercase())
        && !PROIBIDAS.contains(c)
        && !UNIDADE.is_match(c)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoCupom {
    pub codigos: Vec<String>,
    pub menciona_cupom: bool,
    pub off_reais: Option<Centavos>,
    pub off_pct: Option<u8>,
    pub minimo: Option<Centavos>,
    pub teto: Option<Centavos>,
    pub horario_marcado: bool,
    pub exige_cartao: Option<String>,
}

impl InfoCupom {
    /// O post anuncia um cupom? (código, ou valor de desconto falando de cupom, ou horário marcado)
    pub fn eh_cupom(&self) -> bool {
        !self.codigos.is_empty()
            || (self.menciona_cupom && (self.off_reais.is_some() || self.off_pct.is_some()))
            || self.horario_marcado
    }

    /// Chave estável para não alertar o mesmo cupom vindo de vários canais.
    pub fn chave(&self, loja: Option<&str>) -> String {
        let loja = loja.unwrap_or("?");
        if !self.codigos.is_empty() {
            let mut c = self.codigos.clone();
            c.sort();
            return format!("cupom:{}", c.join("|"));
        }
        format!(
            "cupom:{loja}:{}:{}:{}",
            self.off_reais.map(|v| v.0).unwrap_or(0),
            self.off_pct.unwrap_or(0),
            self.minimo.map(|v| v.0).unwrap_or(0)
        )
    }
}

pub fn extrair_cupom(texto: &str) -> InfoCupom {
    let sem_url = URL.replace_all(texto, " ");
    let menciona = MENCIONA.is_match(&sem_url);

    let mut codigos: Vec<String> = Vec::new();
    let mut push = |c: &str| {
        if parece_codigo(c) && !codigos.iter().any(|x| x == c) {
            codigos.push(c.to_string());
        }
    };
    if menciona {
        // Em ordem de aparição no texto.
        let mut achados: Vec<(usize, String)> = Vec::new();
        for c in APOS_PALAVRA.captures_iter(&sem_url) {
            let m = c.get(1).expect("grupo 1");
            achados.push((m.start(), m.as_str().to_string()));
        }
        for c in SOZINHO.captures_iter(&sem_url) {
            let m = c.get(1).expect("grupo 1");
            achados.push((m.start(), m.as_str().to_string()));
        }
        for linha_ini in linhas_com_offset(&sem_url) {
            let (ini, linha) = linha_ini;
            if MENCIONA.is_match(linha) {
                for m in SOLTO.find_iter(linha) {
                    achados.push((ini + m.start(), m.as_str().to_string()));
                }
            }
            if LINHA_DE_DESCONTO.is_match(linha) {
                for re in [&*INICIO_DE_LINHA, &*FIM_DE_LINHA] {
                    if let Some(m) = re.captures(linha).and_then(|c| c.get(1)) {
                        achados.push((ini + m.start(), m.as_str().to_string()));
                    }
                }
            }
        }
        achados.sort_by_key(|(pos, _)| *pos);
        for (_, c) in &achados {
            push(c);
        }
    }

    let max_reais = |re: &Regex| re.captures_iter(&sem_url).filter_map(|c| Centavos::parse_brl(&c[1])).max();
    InfoCupom {
        codigos,
        menciona_cupom: menciona,
        off_reais: max_reais(&OFF_REAIS),
        off_pct: OFF_PCT.captures_iter(&sem_url).filter_map(|c| c[1].parse::<u8>().ok()).filter(|p| *p > 0).max(),
        minimo: MINIMO.captures(&sem_url).and_then(|c| Centavos::parse_brl(&c[1])),
        teto: max_reais(&TETO),
        horario_marcado: menciona && HORARIO.is_match(&sem_url),
        exige_cartao: CARTAO.captures(&sem_url).map(|c| c[1].to_lowercase()),
    }
}

fn linhas_com_offset(s: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut ini = 0;
    s.split('\n').map(move |l| {
        let r = (ini, l);
        ini += l.len() + 1;
        r
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    fn cod(t: &str) -> Vec<String> {
        extrair_cupom(t).codigos
    }

    #[test]
    fn falsos_positivos_vistos_ao_vivo() {
        assert_eq!(cod("CUPOM MAGALU APP\n10% OFF em Compras até R$ 1.000\nUse o Cupom:\nCUPOMAPPNATALINO"), ["CUPOMAPPNATALINO"]);
        assert_eq!(cod("🔥\nSAIUU CUPOM MERCADO LIVRE!\n🎟️\nVFMELI\n20% OFF acima de R$129"), ["VFMELI"]);
        assert!(cod("Ventilador de Mesa Prime 6 pás 60W AVTE01\nR$ 76,00\n1º Resgate Cupom aqui\n:\n20% OFF acima de R$40").is_empty());
        assert_eq!(cod("Use o Cupom: CUPOM5000TVSSG"), ["CUPOM5000TVSSG"]);
    }

    #[test]
    fn codigos_que_o_pega_oferta_perdia() {
        assert_eq!(cod("🔥\nCupom KaBuM!\n🏷\n10% OFF Site Todo:\nSOTEMNOKABUM\n🔗\nLista:"), ["SOTEMNOKABUM"]);
        assert_eq!(cod("🔥\nCupom Magalu APP\n🎟\nR$350 OFF em R$3000 -\nINFLU350BLACK\nTeste aqui :"), ["INFLU350BLACK"]);
    }

    #[test]
    fn amostras_do_telegram_jsonl() {
        assert_eq!(cod("+Cupom Amazon em\nELETRÔNICOS\n#anúncio\n12\n% OFF Limitado a R$300 -\nELETROBLACK\n📌\nTESTE AQUI:"), ["ELETROBLACK"]);
        assert_eq!(cod("Cupom Mercado Livre: R$ 250 OFF acima de R$ 2.499 (Produtos selecionados)\n☝️\nUse o Cupom:\nAPROVEITA"), ["APROVEITA"]);
        assert_eq!(cod("🔥\nCupons Mercado Livre!\n✅\n15% OFF\n—\nGARANTAJAHJ\nCompra mínima: R$ 149,00"), ["GARANTAJAHJ"]);
        assert_eq!(cod("Cupom Mercado Livre: R$ 150 OFF acima de R$ 599\n☝️\nUse o Cupom:\nTDS100BF26\n‼️\nESGOTA RÁPIDO!"), ["TDS100BF26"]);
        assert!(cod("Black Friday Shopee\n🕐\nComeça Hoje às 20h\n🏷️\nR$ 23 milhões em cupons\n50% OFF Shopee Vip").is_empty());
        assert!(cod("Ofertas sem cupom: LINK https://x.com/ABC123").is_empty());
    }

    #[test]
    fn codigo_com_emoji_na_mesma_linha() {
        assert_eq!(cod("🔥 SAIUU CUPOM MERCADO LIVRE! 🏃‍♂️ ✅
CLIQUE ABAIXO, ATIVE O CUPOM
🎟️ VFMELI
20% OFF acima de R$129"), ["VFMELI"]);
        assert_eq!(cod("Cupom:
👉 *PRIME10* 👈"), ["PRIME10"]);
    }

    #[test]
    fn codigo_no_inicio_ou_fim_da_linha() {
        let lista = "🔥 Cupons Mercado Livre! (Produtos Selecionados)

☝️ MELIQJ - R$ 100 OFF acima de R$ 999
☝️ 6OMELI - R$ 40 OFF acima de R$ 399
☝️ WJMELI - R$ 20 OFF acima de R$ 119
☝️ PROMOTECHCASA - 10% OFF acima de R$ 199";
        assert_eq!(cod(lista), ["MELIQJ", "6OMELI", "WJMELI", "PROMOTECHCASA"]);
        assert_eq!(cod("🔥 Cupom Magalu APP

🏷 10% OFF em Compras até R$ 1000: CUPOMAPPNATALINO

Teste aqui :"), ["CUPOMAPPNATALINO"]);
        assert_eq!(cod("Cupom Mercado Livre em SELECIONADOS
🏷 20% OFF em R$ 129, Limite de R$ 50 OFF: VFMELI
🔗 Lista:"), ["VFMELI"]);
        assert_eq!(cod("Cupom Amazon #anuncio

R$ 230 OFF em R$ 1499: BLACKSABADO
📌 RESGATE AQUI:"), ["BLACKSABADO"]);
        assert_eq!(
            cod("LISTÃO Cupom Amazon #anúncio

25% OFF máx R$500 (Eletrônicos) 25IMPERDIVEL
25% off em Apple, limitado a R$ 1.000: IMPERDIVEL25"),
            ["25IMPERDIVEL", "IMPERDIVEL25"]
        );
        // modelo no fim de linha de produto (sem OFF/%) não vira código
        assert!(cod("Cupom na página
Monitor Gamer LG 27 polegadas 27G411B").is_empty());
    }

    #[test]
    fn valores_minimo_teto() {
        let i = extrair_cupom("🏷\n40% OFF em R$ 119, Limite de R$ 100 OFF:\nNDCNHS78\nCupom Mercado Livre em Selecionados");
        assert_eq!(i.off_pct, Some(40));
        assert_eq!(i.minimo, Some(Centavos(11900)));
        assert_eq!(i.teto, Some(Centavos(10000)));
        let i = extrair_cupom("Cupom Mercado Livre: R$ 250 OFF acima de R$ 1.399\nUse o Cupom:\nNKLCAN79");
        assert_eq!(i.off_reais, Some(Centavos(25000)));
        assert_eq!(i.minimo, Some(Centavos(139900)));
        assert!(i.eh_cupom());
        let i = extrair_cupom("15% OFF — GARANTAJAHJ cupom\nCompra mínima: R$ 149,00 | Desconto máximo: R$ 60,00");
        assert_eq!((i.minimo, i.teto), (Some(Centavos(14900)), Some(Centavos(6000))));
    }

    #[test]
    fn percentual_exige_off_ou_desconto() {
        assert_eq!(extrair_cupom("Cupom com 12% de juros").off_pct, None);
        assert_eq!(extrair_cupom("cupom 15% OFF").off_pct, Some(15));
    }

    #[test]
    fn horario_marcado_e_cartao() {
        let i = extrair_cupom("Cupom Shopee:\nR$ 20 OFF em R$ 59 (Cartão Nubank)\nResgate agora para usar meia-noite");
        assert!(i.horario_marcado);
        assert_eq!(i.exige_cartao.as_deref(), Some("nubank"));
        assert!(i.eh_cupom());
        assert!(!extrair_cupom("Começa hoje às 20h a live").horario_marcado);
    }

    #[test]
    fn mesmo_cupom_mesma_chave() {
        let a = extrair_cupom("Use o cupom VFMELI");
        let b = extrair_cupom("🎟️ cupom:\nVFMELI\n20% OFF");
        assert_eq!(a.chave(Some("mercadolivre")), b.chave(None));
    }
}
