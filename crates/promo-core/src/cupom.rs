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
    rx(r#"(?i:\b(?:cupo(?:m|ns)(?:\s+(?:no|do|pelo)\s+app)?|c[oó]digo|code)\b)\s*[:\-–—]?\s*[`"'*]?([A-Za-z0-9_\-]{4,22})\b"#)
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
    rx(r"(?i)(?:limit(?:e|ado|ada)\s*(?:de|a|em)?|teto\s*(?:de)?|desconto\s+m[aá]ximo|m[aá]x(?:imo)?\.?\s*(?:de)?)\s*:?\s*R\$\s*(NUM)")
});
static MINIMO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?:acima\s+de|compras?\s+(?:a\s+partir\s+)?de|compra\s+m[ií]nima\s*:?|m[ií]nimo\s*(?:de)?\s*:?|(?:off|desconto)\s+em)\s*R\$\s*(NUM)")
});
/// "R$150 OFF em 1199: MELIQDA" (mínimo sem "R$", só com 3+ dígitos para não pegar "em 2 produtos").
static MINIMO_SEM_RS: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)(?:off|desconto)\s+em\s+(\d{1,3}(?:\.\d{3})+|\d{3,5})\b"));
static HORARIO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?:\b(?:[àa]s|a\s+partir\s+d[ae]s?|liberad[oa]s?|libera|hoje|amanh[aã])\s+(?:[01]?\d|2[0-3])\s*(?:h|:)\s*[0-5]?\d?\b)|meia[- ]noite|\b(?:[01]?\d|2[0-3]):[0-5]\d\b")
});
static CARTAO: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)cart[aã]o\s+(mercado\s*pago|mp\b|nubank|inter\b|ita[uú]|santander|bradesco|caixa|c6|picpay|elo\b|visa|mastercard)")
});

/// Condições que valem para o post todo, com o rótulo mostrado ao usuário.
static CONDICOES_FIXAS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        (rx(r"(?i)\bapp\b|aplicativo"), "só no app"),
        (
            rx(r"(?i)(?:exclusiv[oa]s?|assinantes?|membros?)\s+(?:para\s+|do\s+)?(?:novos\s+assinantes\s+)?prime\b|\bprime\s+comprando|primeira\s+compra\s+prime"),
            "só para assinantes Prime",
        ),
        (rx(r"(?i)meli\s*\+|meli\s+mais\b"), "só para assinantes Meli+"),
        (rx(r"(?i)primeira\s+compra|novos?\s+(?:clientes?|usu[aá]rios?|compradores?)"), "só na primeira compra"),
        (rx(r"(?i)lojas?\s+oficia(?:l|is)"), "só em lojas oficiais"),
        (
            rx(r"(?i)selecionad[oa]s|participantes|lista\s+de\s+produtos|list[aã]o\s+de\s+produtos|produtos\s+da\s+lista"),
            "só em produtos selecionados",
        ),
        (rx(r"(?i)site\s+todo|loja\s+toda|qualquer\s+produto"), "vale no site todo"),
        (
            rx(r"(?i)\b(?:ative|ativar|resgate|resgatar|adicione|add|destaque|aperte)\b"),
            "precisa resgatar/ativar o cupom antes",
        ),
        (
            rx(r"(?i)esgota|quantidade\s+limitada|primeiros\s+\d+|poucas\s+unidades|limitado\s+a\s+\d+\s+(?:usos|resgates|cupons)"),
            "quantidade limitada",
        ),
        (
            rx(r"(?i)\b(?:apenas|somente|s[oó])\s+(?:no\s+|via\s+)?pix\b|pagamento\s+[àa]\s+vista"),
            "só no Pix/à vista",
        ),
    ]
});
static VALIDADE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?:v[aá]lid[oa]|vale)\s+at[eé]\s+[^\n.,!]{2,25}|\bexpira\s+[^\n.,!]{2,20}|\b\d{1,2}\s*h\s+expira|\bat[eé]\s+(?:hoje|amanh[aã])\b|\bs[oó]\s+hoje\b")
});
static USO_POR: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)\b\d+\s*(?:uso|vez(?:es)?)\s+por\s+(?:cpf|cliente|conta|pessoa|usu[aá]rio)|\buso\s+[úu]nico")
});
/// "Válido em itens de ferramentas e construção."
static VALIDO_EM: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)v[aá]lid[oa]\s+(?:em|para|nos?|nas?)\s+(?:itens\s+(?:de\s+)?)?([^\n.!]{3,50})")
});
/// Texto entre parênteses na linha do código: "(Eletrônicos)", "(Exclusivo Meli+)".
static PARENTESES: LazyLock<Regex> = LazyLock::new(|| rx(r"\(([^()\n]{3,40})\)"));
static PARENTESES_RUIDO: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)r\$|limit|\d+\s*x\b|consult|^\s*pix|^\s*app\s*$"));
/// "25% off em Eletrônicos - 25IMPERDIVEL": categoria depois de "off em".
static OFF_EM_CATEGORIA: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)\b(?:off|desconto)\s+em\s+(\p{L}[\p{L} ]{2,30}?)\s*(?:[,:\-–—(]|$)"));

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
    /// Condições que valem para o post todo ("só no app", "só para assinantes Prime"...).
    #[serde(default)]
    pub condicoes: Vec<String>,
    /// Um item por código, na mesma ordem de `codigos`, com o que a linha dele diz.
    #[serde(default)]
    pub detalhes: Vec<DetalheCodigo>,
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
            return chave_de_codigos(self.codigos.iter().map(String::as_str));
        }
        format!(
            "cupom:{loja}:{}:{}:{}",
            self.off_reais.map(|v| v.0).unwrap_or(0),
            self.off_pct.unwrap_or(0),
            self.minimo.map(|v| v.0).unwrap_or(0)
        )
    }

    /// O post inteiro como um detalhe (para post de um código só, sem preço de produto).
    pub fn como_detalhe(&self) -> DetalheCodigo {
        DetalheCodigo {
            off_reais: self.off_reais,
            off_pct: self.off_pct,
            minimo: self.minimo,
            teto: self.teto,
            ..Default::default()
        }
    }
}

/// `cupom:A|B` com os códigos em ordem alfabética.
pub fn chave_de_codigos<'a>(codigos: impl Iterator<Item = &'a str>) -> String {
    let mut c: Vec<&str> = codigos.collect();
    c.sort_unstable();
    format!("cupom:{}", c.join("|"))
}

/// Um código do post e o que vale para ele. Em lista de cupons ("Listão") cada linha tem
/// valor, mínimo e categoria próprios; o valor do post inteiro misturaria tudo.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetalheCodigo {
    pub codigo: String,
    pub off_reais: Option<Centavos>,
    pub off_pct: Option<u8>,
    pub minimo: Option<Centavos>,
    pub teto: Option<Centavos>,
    /// Condições da linha do código: categoria, "Exclusivo Meli+"...
    #[serde(default)]
    pub condicoes: Vec<String>,
    /// Preenchido pelo motor quando o valor não está neste post mas já foi visto num post
    /// do próprio cupom: de onde veio (canal e quando).
    #[serde(default)]
    pub conferido_em: Option<String>,
    /// Preenchido pelo motor: em quantas ofertas de produto diferentes o código já apareceu.
    #[serde(default)]
    pub visto_em_ofertas: u32,
}

impl DetalheCodigo {
    pub fn tem_valor(&self) -> bool {
        self.off_reais.is_some() || self.off_pct.is_some()
    }

    /// "R$ 100,00 OFF · mínimo R$ 999,00 · limite R$ 150,00 · Eletrônicos"
    pub fn resumo(&self) -> String {
        let mut p = Vec::new();
        if let Some(v) = self.off_reais {
            p.push(format!("{v} OFF"));
        }
        if let Some(v) = self.off_pct {
            p.push(format!("{v}% OFF"));
        }
        if !self.tem_valor() {
            p.push("valor não informado".into());
        }
        if let Some(m) = self.minimo {
            p.push(format!("mínimo {m}"));
        }
        if let Some(t) = self.teto {
            p.push(format!("limite {t}"));
        }
        p.extend(self.condicoes.iter().cloned());
        p.join(" · ")
    }

    /// Completa o que falta com o que se sabe de outro lugar (post do cupom, post inteiro).
    pub fn completar(&mut self, de: &DetalheCodigo) {
        if !self.tem_valor() {
            self.off_reais = de.off_reais;
            self.off_pct = de.off_pct;
        }
        self.minimo = self.minimo.or(de.minimo);
        self.teto = self.teto.or(de.teto);
        for c in &de.condicoes {
            if !self.condicoes.contains(c) {
                self.condicoes.push(c.clone());
            }
        }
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

    let valores = Valores::de(&sem_url);
    let detalhes = codigos
        .iter()
        .map(|c| detalhe_do_codigo(&sem_url, c, &codigos))
        .collect();
    InfoCupom {
        menciona_cupom: menciona,
        off_reais: valores.off_reais,
        off_pct: valores.off_pct,
        minimo: valores.minimo,
        teto: valores.teto,
        horario_marcado: menciona && HORARIO.is_match(&sem_url),
        exige_cartao: CARTAO.captures(&sem_url).map(|c| c[1].to_lowercase()),
        condicoes: if menciona { condicoes_do_post(&sem_url) } else { Vec::new() },
        detalhes,
        codigos,
    }
}

#[derive(Debug, Default)]
struct Valores {
    off_reais: Option<Centavos>,
    off_pct: Option<u8>,
    minimo: Option<Centavos>,
    teto: Option<Centavos>,
}

impl Valores {
    fn de(t: &str) -> Self {
        let max_reais = |re: &Regex| re.captures_iter(t).filter_map(|c| Centavos::parse_brl(&c[1])).max();
        Valores {
            off_reais: max_reais(&OFF_REAIS),
            off_pct: OFF_PCT.captures_iter(t).filter_map(|c| c[1].parse::<u8>().ok()).filter(|p| *p > 0).max(),
            minimo: MINIMO
                .captures(t)
                .or_else(|| MINIMO_SEM_RS.captures(t))
                .and_then(|c| Centavos::parse_brl(&c[1])),
            teto: max_reais(&TETO),
        }
        .sem_teto_como_valor()
    }

    /// "30% OFF, máx de R$55 OFF": o "R$ 55 OFF" é o limite do percentual, não outro desconto.
    fn sem_teto_como_valor(mut self) -> Self {
        if self.off_pct.is_some() && self.off_reais.is_some() && self.off_reais == self.teto {
            self.off_reais = None;
        }
        self
    }

    fn tem_valor(&self) -> bool {
        self.off_reais.is_some() || self.off_pct.is_some()
    }
}

/// Valor e condições de um código, lidos na linha dele; se a linha só tem o código
/// ("Use o Cupom:\nVFMELI"), nas até 3 linhas de cima que não são de outro código.
fn detalhe_do_codigo(texto: &str, codigo: &str, todos: &[String]) -> DetalheCodigo {
    let linhas: Vec<&str> = texto.lines().collect();
    let tem_codigo = |l: &str, c: &str| l.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')).any(|p| p == c);
    let mut d = DetalheCodigo { codigo: codigo.to_string(), ..Default::default() };
    let Some(i) = linhas.iter().position(|l| tem_codigo(l, codigo)) else { return d };
    let de_outro = |l: &str| todos.iter().any(|c| c != codigo && tem_codigo(l, c));
    let mut origem = vec![linhas[i]];
    if !Valores::de(linhas[i]).tem_valor()
        && let Some(acima) = linhas[i.saturating_sub(3)..i]
            .iter()
            .rev()
            .take_while(|l| !de_outro(l))
            .find(|l| Valores::de(l).tem_valor())
    {
        origem.push(acima);
    }
    let juntas = origem.join("\n");
    let v = Valores::de(&juntas);
    d.off_reais = v.off_reais;
    d.off_pct = v.off_pct;
    d.minimo = v.minimo;
    d.teto = v.teto;
    d.condicoes = condicoes_da_linha(&juntas);
    d
}

fn empurrar(v: &mut Vec<String>, c: String) {
    if !v.contains(&c) {
        v.push(c);
    }
}

/// Categoria e afins da linha do código.
fn condicoes_da_linha(linha: &str) -> Vec<String> {
    let mut out = Vec::new();
    for c in OFF_EM_CATEGORIA.captures_iter(linha) {
        let cat = c[1].trim();
        let low = cat.to_lowercase();
        if !low.starts_with("compra") && !low.starts_with("produto") && !low.starts_with("selecionad") {
            empurrar(&mut out, format!("em {cat}"));
        }
    }
    for c in PARENTESES.captures_iter(linha) {
        let dentro = c[1].trim();
        if !PARENTESES_RUIDO.is_match(dentro) {
            empurrar(&mut out, dentro.to_string());
        }
    }
    out
}

/// Condições que valem para o post todo, na ordem fixa de [`CONDICOES_FIXAS`].
fn condicoes_do_post(t: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (re, rotulo) in CONDICOES_FIXAS.iter() {
        if re.is_match(t) {
            empurrar(&mut out, (*rotulo).to_string());
        }
    }
    if let Some(c) = CARTAO.captures(t) {
        empurrar(&mut out, format!("pagando com cartão {}", c[1].trim()));
    }
    if let Some(m) = HORARIO.find(t) {
        empurrar(&mut out, format!("libera em horário marcado ({})", m.as_str().trim()));
    }
    if let Some(m) = VALIDADE.find(t) {
        empurrar(&mut out, format!("validade: {}", m.as_str().trim()));
    }
    if let Some(m) = USO_POR.find(t) {
        empurrar(&mut out, m.as_str().trim().to_lowercase());
    }
    for c in VALIDO_EM.captures_iter(t) {
        let onde = c[1].trim();
        if !onde.to_lowercase().starts_with("at") {
            empurrar(&mut out, format!("vale em {onde}"));
        }
    }
    out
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

    fn resumos(t: &str) -> Vec<String> {
        extrair_cupom(t).detalhes.iter().map(|d| format!("{}: {}", d.codigo, d.resumo())).collect()
    }

    #[test]
    fn listao_cada_codigo_com_seu_valor() {
        let t = "Listão Cupom Mercado Livre  #anúncio

R$100 OFF em 999: MELIQJ
R$20 OFF em 119: WJMELI
✅ Ative aqui para ajudar o grupo:
https://mercadolivre.com.br/sec/1Z1EU2B

-Categorias:
10% OFF, limite de R$150 (Tecnologia e Eletrodom): PROMOTECHCASA
12% OFF (Brinquedos): MUNDOINFANTIL";
        assert_eq!(
            resumos(t),
            [
                "MELIQJ: R$ 100,00 OFF · mínimo R$ 999,00",
                "WJMELI: R$ 20,00 OFF · mínimo R$ 119,00",
                "PROMOTECHCASA: 10% OFF · limite R$ 150,00 · Tecnologia e Eletrodom",
                "MUNDOINFANTIL: 12% OFF · Brinquedos",
            ]
        );
        let i = extrair_cupom(t);
        assert!(i.condicoes.contains(&"precisa resgatar/ativar o cupom antes".to_string()), "{:?}", i.condicoes);
    }

    #[test]
    fn codigo_sozinho_pega_o_valor_das_linhas_de_cima() {
        assert_eq!(
            resumos("🔥 Cupom Mercado Livre: R$ 200 OFF acima de R$ 1.599\n\n☝️ Use o Cupom: TVMELI\n\n➡️ CONFIRA OS PRODUTOS PARTICIPANTES DO CUPOM:"),
            ["TVMELI: R$ 200,00 OFF · mínimo R$ 1.599,00"]
        );
        assert_eq!(
            resumos("Cupom Amazon #anuncio\n\n25% off em Eletrônicos - 25IMPERDIVEL\n✅ Lista:\n\n30% off em Casa e Entretenimento - IMPERDIVEL30"),
            ["25IMPERDIVEL: 25% OFF · em Eletrônicos", "IMPERDIVEL30: 30% OFF · em Casa e Entretenimento"]
        );
        assert_eq!(resumos("Cupom Amazon\n\n30% OFF, máx de R$55 OFF: DOMINGO30OFF"), ["DOMINGO30OFF: 30% OFF · limite R$ 55,00"]);
    }

    #[test]
    fn cupom_em_oferta_de_produto_sem_valor() {
        let i = extrair_cupom("Purificador Água E-due Ibbl | De R$1.100,00 Por R$ 399,49\n\n☝️ Use o Cupom: CASAMELI\n🚛 Frete Grátis (Consultar CEP)\n✅ Valor apenas no pagamento à vista");
        assert_eq!(i.detalhes.len(), 1);
        assert!(!i.detalhes[0].tem_valor());
        assert_eq!(i.detalhes[0].resumo(), "valor não informado");
        assert_eq!(i.condicoes, ["só no Pix/à vista"]);
        let i = extrair_cupom("APP: Samsung Galaxy S25 Ultra\n\n🔥 R$ 4.265 no PIX\n🏷 Cupons no APP: CUPOMAPPNATALINO ou LU350\n\n🛒Compre aqui:");
        assert_eq!(i.codigos, ["CUPOMAPPNATALINO", "LU350"]);
        assert_eq!(i.condicoes, ["só no app"]);
    }

    #[test]
    fn condicoes_do_post() {
        let c = |t: &str| extrair_cupom(t).condicoes;
        assert_eq!(
            c("Cupom Amazon #anuncio\n\n20% OFF em R$120, limite R$30: ELO20PRIME\n-Exclusivo prime comprando com cartão Elo\n📌 RESGATE NESSE PRODUTO:"),
            ["só para assinantes Prime", "precisa resgatar/ativar o cupom antes", "pagando com cartão Elo"]
        );
        assert_eq!(
            c("Cupom Amazon (APP) para Primeira Compra Prime #anúncio\n\n50% OFF em R$80, limite R$50: TORCIDA50"),
            ["só no app", "só para assinantes Prime", "só na primeira compra"]
        );
        assert_eq!(
            c("🔥 Cupom Mercado Livre: 10% OFF acima de R$ 129 (Limite R$ 40)\n\n☝️ Use o Cupom: OBRAPRO\n\n‼️Válido em itens de ferramentas e construção."),
            ["vale em ferramentas e construção"]
        );
        assert_eq!(
            c("🔥 Cupom Mercado Livre: 20% OFF acima de R$ 129 (Limite: R$ 50) em Lojas Oficiais\n\n☝️ Use o Cupom: VFMELI"),
            ["só em lojas oficiais"]
        );
        assert_eq!(
            c("00H EXPIRA!! Cupons Black Friday Amazon (Exclusivo Prime) #anúncio\n\n25% off em Eletrônicos - 25IMPERDIVEL"),
            ["só para assinantes Prime", "validade: 00H EXPIRA"]
        );
        assert_eq!(c("Cupom Magalu: 10% OFF\nUse o cupom ABC123\nVálido até 23h59 de hoje, 1 uso por CPF"), ["validade: Válido até 23h59 de hoje", "1 uso por cpf"]);
        assert!(c("Fone R$ 99 no Pix").is_empty(), "sem falar de cupom não lista condição");
    }
}
