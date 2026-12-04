//! Normalização de texto para comparar termos: sem acento, minúsculo, só letras/números.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Minúsculo e sem acento, preservando o resto (pontuação, quebras de linha).
pub fn sem_acento(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}

/// Forma usada para casar termos: `" smart tv 65 c7k "` (com espaço nas pontas).
/// Tudo que não é letra/número/`+`/`-` vira espaço, espaços repetidos viram um.
pub fn para_busca(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push(' ');
    let mut ultimo_espaco = true;
    for c in sem_acento(s).chars() {
        if c.is_alphanumeric() || c == '+' || c == '-' {
            out.push(c);
            ultimo_espaco = false;
        } else if !ultimo_espaco {
            out.push(' ');
            ultimo_espaco = true;
        }
    }
    if !ultimo_espaco {
        out.push(' ');
    }
    out
}

/// Título normalizado para dedupe entre fontes (sem espaço nas pontas).
pub fn titulo_dedup(s: &str) -> String {
    para_busca(s).trim().to_string()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn normaliza() {
        assert_eq!(sem_acento("Elástico ÚLTIMO"), "elastico ultimo");
        assert_eq!(para_busca("Smart TV 65\" C7K!"), " smart tv 65 c7k ");
        assert_eq!(para_busca("  "), " ");
        assert_eq!(titulo_dedup("Barra-de porta (Domyos)"), "barra-de porta domyos");
    }
}
