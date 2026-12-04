//! Dinheiro em centavos inteiros: nada de float no domínio.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Centavos(pub i64);

impl Centavos {
    pub const ZERO: Centavos = Centavos(0);

    pub fn de_reais(reais: i64) -> Self {
        Centavos(reais * 100)
    }

    /// Lê um valor em reais escrito no padrão brasileiro.
    ///
    /// `"3.123,90"` → 312390, `"1.548"` → 154800 (ponto de milhar), `"79,52"` → 7952,
    /// `"1999"` → 199900, `"299.90"` → 29990 (ponto decimal, como em JSON-LD).
    pub fn parse_brl(s: &str) -> Option<Self> {
        let s = s.trim().trim_end_matches(['.', ',']);
        if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') {
            return None;
        }
        let (inteiro, frac): (String, &str) = if let Some((i, f)) = s.rsplit_once(',') {
            (i.replace('.', ""), f)
        } else if let Some((i, f)) = s.rsplit_once('.') {
            // "1.548" e "1.234.567" são milhar; "299.90" e "299.9" são decimal.
            let milhar = f.len() == 3 && i.split('.').all(|g| !g.is_empty() && g.len() <= 3);
            if milhar { (s.replace('.', ""), "") } else { (i.replace('.', ""), f) }
        } else {
            (s.to_string(), "")
        };
        if inteiro.is_empty() || frac.len() > 2 || inteiro.contains(',') {
            return None;
        }
        let reais: i64 = inteiro.parse().ok()?;
        let cent: i64 = match frac.len() {
            0 => 0,
            1 => frac.parse::<i64>().ok()? * 10,
            _ => frac.parse().ok()?,
        };
        Some(Centavos(reais.checked_mul(100)?.checked_add(cent)?))
    }

    /// Converte um número de JSON (ex.: 299.9) para centavos, arredondando.
    pub fn de_f64(v: f64) -> Option<Self> {
        (v.is_finite() && (0.0..1e13).contains(&v)).then(|| Centavos((v * 100.0).round() as i64))
    }

    pub fn reais_f64(self) -> f64 {
        self.0 as f64 / 100.0
    }
}

impl fmt::Display for Centavos {
    /// `R$ 1.234,56`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let neg = self.0 < 0;
        let abs = self.0.unsigned_abs();
        let reais = (abs / 100).to_string();
        let mut agrupado = String::new();
        for (i, c) in reais.chars().enumerate() {
            if i > 0 && (reais.len() - i).is_multiple_of(3) {
                agrupado.push('.');
            }
            agrupado.push(c);
        }
        write!(f, "{}R$ {},{:02}", if neg { "-" } else { "" }, agrupado, abs % 100)
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn le_formatos_brasileiros() {
        assert_eq!(Centavos::parse_brl("3.123,90"), Some(Centavos(312390)));
        assert_eq!(Centavos::parse_brl("1.548"), Some(Centavos(154800)));
        assert_eq!(Centavos::parse_brl("79,52"), Some(Centavos(7952)));
        assert_eq!(Centavos::parse_brl("1999"), Some(Centavos(199900)));
        assert_eq!(Centavos::parse_brl("299.90"), Some(Centavos(29990)));
        assert_eq!(Centavos::parse_brl("299.9"), Some(Centavos(29990)));
        assert_eq!(Centavos::parse_brl("1.234.567,8"), Some(Centavos(123456780)));
        assert_eq!(Centavos::parse_brl("40,"), Some(Centavos(4000)));
        assert_eq!(Centavos::parse_brl(""), None);
        assert_eq!(Centavos::parse_brl("abc"), None);
        assert_eq!(Centavos::parse_brl("1,2,3"), None);
    }

    #[test]
    fn formata_em_reais() {
        assert_eq!(Centavos(312390).to_string(), "R$ 3.123,90");
        assert_eq!(Centavos(5).to_string(), "R$ 0,05");
        assert_eq!(Centavos(100000000).to_string(), "R$ 1.000.000,00");
    }
}
