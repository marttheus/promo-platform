//! Regra de casamento tirada só do título do monitor ("Daikin EcoSwing Smart Gold 9000"),
//! para quem não quer pensar em palavras-chave.
//!
//! - número ou modelo com número (`9000`, `16GB`, `Watch8`) é sempre exigido;
//! - das outras palavras, pode faltar 1 a cada 3: o anúncio raramente repete o título todo;
//! - variações de escrita contam: `16GB`/`16 GB`, `9000`/`9.000`, `EcoSwing`/`Eco Swing`.

use crate::termos::Termo;
use crate::texto::{para_busca, sem_acento};
use regex::Regex;
use std::sync::LazyLock;

fn re(s: &str) -> Regex {
    Regex::new(s).expect("regex fixa válida")
}

static NUMERO: LazyLock<Regex> = LazyLock::new(|| re(r"^\d+$"));
static MILHAR: LazyLock<Regex> = LazyLock::new(|| re(r"^\d{1,3}\.\d{3}$"));
static NUMERO_UNIDADE: LazyLock<Regex> = LazyLock::new(|| re(r"^(\d+)(\p{L}+)$"));
static LETRAS_NUMERO: LazyLock<Regex> = LazyLock::new(|| re(r"^(\p{L}+)(\d+)$"));
static COMPOSTA: LazyLock<Regex> = LazyLock::new(|| re(r"(\p{Ll})(\p{Lu})"));

/// Palavras que não dizem nada sobre o produto.
const VAZIAS: [&str; 20] = [
    "de", "da", "do", "das", "dos", "e", "com", "para", "pra", "em", "no", "na", "por", "ate", "sem", "ou", "um", "uma",
    "the", "novo",
];
/// Unidade escrita separada do número: vira uma coisa só ("16 GB" = "16GB").
const UNIDADES: [&str; 11] = ["gb", "tb", "mb", "ml", "kg", "mm", "cm", "hz", "mhz", "mah", "w"];
/// Unidade que cada anúncio escreve de um jeito ("BTU/h", "pol", aspas): só o número importa.
const UNIDADES_SOLTAS: [&str; 7] = ["btu", "btus", "btuh", "pol", "polegada", "polegadas", "litros"];

struct Palavra {
    texto: String,
    tem_numero: bool,
}

fn palavras(titulo: &str) -> Vec<Palavra> {
    let mut out: Vec<Palavra> = Vec::new();
    for bruta in titulo.split(|c: char| c.is_whitespace() || "()[]{}|,;\"'“”".contains(c)) {
        let bruta = if sem_acento(bruta) == "btu/h" { "btu" } else { bruta };
        let sem_ponto = if MILHAR.is_match(bruta) { bruta.replace('.', "") } else { bruta.to_string() };
        for p in sem_ponto.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '+') {
            let p = p.trim_matches('-');
            let norm = sem_acento(p);
            let tem_numero = p.chars().any(|c| c.is_ascii_digit());
            if p.is_empty() || VAZIAS.contains(&norm.as_str()) {
                continue;
            }
            let depois_de_numero = out.last().is_some_and(|a| NUMERO.is_match(&a.texto));
            if depois_de_numero && UNIDADES_SOLTAS.contains(&norm.as_str()) {
                continue;
            }
            if depois_de_numero && UNIDADES.contains(&norm.as_str()) {
                let anterior = out.last_mut().expect("há palavra anterior");
                anterior.texto.push_str(p);
                continue;
            }
            // Letra solta não identifica nada.
            if !tem_numero && norm.chars().count() < 2 {
                continue;
            }
            let texto = match NUMERO_UNIDADE.captures(p) {
                Some(c) if UNIDADES_SOLTAS.contains(&sem_acento(&c[2]).as_str()) => c[1].to_string(),
                _ => p.to_string(),
            };
            out.push(Palavra { texto, tem_numero });
        }
    }
    out
}

/// A palavra e suas outras grafias, na sintaxe de alternativas dos termos (`16GB|16 GB`).
fn com_variacoes(p: &str) -> String {
    let mut v = vec![p.to_string()];
    if NUMERO.is_match(p) && (4..=6).contains(&p.len()) {
        let (milhar, resto) = p.split_at(p.len() - 3);
        v.push(format!("{milhar}.{resto}"));
    }
    if let Some(c) = NUMERO_UNIDADE.captures(p).or_else(|| LETRAS_NUMERO.captures(p)) {
        v.push(format!("{} {}", &c[1], &c[2]));
    }
    let separada = COMPOSTA.replace_all(p, "$1 $2");
    if separada != p && separada.split(' ').all(|x| x.chars().count() >= 3) {
        v.push(separada.into_owned());
    }
    if p.contains('-') {
        v.push(p.replace('-', " "));
        v.push(p.replace('-', ""));
    }
    v.join("|")
}

#[derive(Debug, Clone)]
pub struct RegraTitulo {
    exigidos: Vec<Termo>,
    palavras: Vec<Termo>,
    podem_faltar: usize,
}

impl RegraTitulo {
    /// `None` se o título não tem nada que sirva para procurar.
    pub fn de(titulo: &str) -> Option<Self> {
        let (com_numero, sem_numero): (Vec<_>, Vec<_>) = palavras(titulo).into_iter().partition(|p| p.tem_numero);
        let compilar = |v: Vec<Palavra>| -> Vec<Termo> {
            v.iter().filter_map(|p| Termo::parse(&com_variacoes(&p.texto)).ok()).collect()
        };
        let (exigidos, palavras) = (compilar(com_numero), compilar(sem_numero));
        if exigidos.is_empty() && palavras.is_empty() {
            return None;
        }
        let podem_faltar = palavras.len() / 3;
        Some(RegraTitulo { exigidos, palavras, podem_faltar })
    }

    pub fn casa(&self, texto: &str) -> bool {
        let (busca, minusculo) = (para_busca(texto), sem_acento(texto));
        let falta = |t: &&Termo| !t.casa(&busca, &minusculo);
        !self.exigidos.iter().any(|t| falta(&t)) && self.palavras.iter().filter(falta).count() <= self.podem_faltar
    }
}

/// Busca mais curta para quando o título inteiro não acha nada (o site exige todas as
/// palavras): as duas primeiras palavras e os números. `None` se não encurta.
pub fn busca_curta(titulo: &str) -> Option<String> {
    let todas = palavras(titulo);
    let mut comuns = 0;
    let curtas: Vec<&str> = todas
        .iter()
        .filter(|p| {
            comuns += usize::from(!p.tem_numero);
            p.tem_numero || comuns <= 2
        })
        .map(|p| p.texto.as_str())
        .collect();
    (!curtas.is_empty() && curtas.join(" ").to_lowercase() != titulo.trim().to_lowercase()).then(|| curtas.join(" "))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn casa(titulo: &str, texto: &str) -> bool {
        RegraTitulo::de(titulo).unwrap().casa(texto)
    }

    // Anúncios reais do Pelando, 2026-12-26.
    #[test]
    fn titulo_acha_o_anuncio_real_e_nao_o_resto_da_marca() {
        let t = "Samsung WindFree Pro Energy 9000";
        assert!(casa(t, "Ar Condicionado Split Inverter Samsung WindFree Pro Energy 9000 BTU Sem Vento Frio 220V"));
        assert!(casa(t, "Ar-condicionado Samsung Wind Free Pro Energy 9.000 BTUs"));
        assert!(!casa(t, "[App] Fone Bluetooth Samsung Buds Core Cancelamento Ruído"));
        assert!(!casa(t, "Smartwatch Samsung Galaxy Watch8 44mm Branco"));
        assert!(!casa(t, "Ar Condicionado Samsung WindFree Pro Energy 12000 BTU"));

        let t = "Daikin EcoSwing Smart Gold 9000";
        assert!(casa(t, "Ar Condiconado Inverter Daikin Ecoswing Gold 9000 Btus Frio 220v R-32"));
        assert!(!casa(t, "Ar Condicionado Inverter Daikin Full 9000 Btus Frio R32 Branco"));
        assert!(!casa(t, "Smart TV LG 55\" 4K UHD NANO AI LED (55UN85CBPSA)"));
        assert!(!casa(t, "Smartphone Motorola Edge 60 PRO 5G - 256GB Tela Quad-Curve"));
    }

    #[test]
    fn grafias_de_numero_e_unidade() {
        for t in ["Memória RAM 16GB", "memoria ram 16 gb"] {
            assert!(casa(t, "Memória RAM Desktop Crucial 16gb Ddr4 3200mhz"));
            assert!(casa(t, "Kit Memória RAM 16 GB DDR5"));
            assert!(!casa(t, "Memória RAM DDR4 8GB 3200MHz KLLISRE"));
        }
        for t in ["Split 9.000 BTUs", "Split 9000 BTU/h", "Split 9000btus"] {
            assert!(casa(t, "Split Inverter 9000 Btus"), "{t}");
            assert!(casa(t, "Split Inverter 9.000 BTU/h"), "{t}");
        }
        assert!(casa("Roteador Wi-Fi", "Roteador WiFi 6"));
        assert!(casa("Galaxy Watch 8", "Samsung Galaxy Watch 8 44mm"));
    }

    #[test]
    fn titulo_curto_exige_tudo_e_vazio_nao_vira_regra() {
        assert!(!casa("Barra de porta", "Barra de proteína"));
        assert!(casa("Barra de porta", "Barra p/ porta Domyos"));
        assert!(RegraTitulo::de("x").is_none());
        assert!(RegraTitulo::de("de para com").is_none());
    }

    #[test]
    fn busca_curta_fica_com_o_comeco_e_os_numeros() {
        assert_eq!(busca_curta("Daikin EcoSwing Smart Gold 9000 BTUs").as_deref(), Some("Daikin EcoSwing 9000"));
        assert_eq!(busca_curta("Daikin EcoSwing 9000"), None);
        assert_eq!(busca_curta("x"), None);
    }
}
