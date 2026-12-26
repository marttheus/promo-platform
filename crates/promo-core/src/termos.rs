//! Termos de busca configurados pelo usuário.
//!
//! Sintaxe (igual à dos nichos do pega-oferta, mais regex opcional):
//! - `game`   casa o começo de uma palavra (`game`, `gamer`, `games`);
//! - `tv!`    casa só a palavra inteira (não pega `tvbox`);
//! - `smart tv` frase: as palavras em sequência (a última pelo começo);
//! - `wind free|windfree` alternativas: qualquer uma das grafias vale pelo termo;
//! - `re:<regex>` expressão regular sobre o texto sem acento e minúsculo.
//!
//! Acento e maiúsculas não importam em nenhum caso.

use crate::texto::{para_busca, sem_acento};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ErroTermo {
    #[error("termo vazio")]
    Vazio,
    #[error("regex inválida em {termo:?}: {erro}")]
    RegexInvalida { termo: String, erro: String },
}

#[derive(Debug, Clone)]
pub enum Termo {
    Palavra { busca: String, inteira: bool, original: String },
    Regex { re: Regex, original: String },
    /// Grafias diferentes da mesma coisa (`16gb|16 gb`): basta uma.
    Alternativas { opcoes: Vec<Termo>, original: String },
}

impl Termo {
    pub fn parse(bruto: &str) -> Result<Self, ErroTermo> {
        let original = bruto.trim().to_string();
        if let Some(expr) = original.strip_prefix("re:") {
            let re = Regex::new(&format!("(?i){}", sem_acento(expr)))
                .map_err(|e| ErroTermo::RegexInvalida { termo: original.clone(), erro: e.to_string() })?;
            return Ok(Termo::Regex { re, original });
        }
        if original.contains('|') {
            let opcoes = original
                .split('|')
                .filter(|o| !o.trim().is_empty())
                .map(Termo::parse)
                .collect::<Result<Vec<_>, _>>()?;
            return if opcoes.is_empty() { Err(ErroTermo::Vazio) } else { Ok(Termo::Alternativas { opcoes, original }) };
        }
        let (corpo, inteira) = match original.strip_suffix('!') {
            Some(c) => (c, true),
            None => (original.as_str(), false),
        };
        let busca = para_busca(corpo).trim().to_string();
        if busca.is_empty() {
            return Err(ErroTermo::Vazio);
        }
        Ok(Termo::Palavra { busca, inteira, original })
    }

    /// `texto_busca` vem de [`para_busca`]; `texto_bruto` é usado pelas regex.
    pub(crate) fn casa(&self, texto_busca: &str, texto_minusculo: &str) -> bool {
        match self {
            Termo::Alternativas { opcoes, .. } => opcoes.iter().any(|o| o.casa(texto_busca, texto_minusculo)),
            Termo::Palavra { busca, inteira: true, .. } => texto_busca.contains(&format!(" {busca} ")),
            Termo::Palavra { busca, inteira: false, .. } => texto_busca.contains(&format!(" {busca}")),
            Termo::Regex { re, .. } => re.is_match(texto_minusculo),
        }
    }

    pub fn original(&self) -> &str {
        match self {
            Termo::Palavra { original, .. } | Termo::Regex { original, .. } | Termo::Alternativas { original, .. } => {
                original
            }
        }
    }
}

impl fmt::Display for Termo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.original())
    }
}

/// Regra de casamento de um monitor: o texto casa se
/// - nenhum termo de `nenhum` aparece,
/// - todos os termos de `todos` aparecem, e
/// - pelo menos um termo de `algum` aparece (se houver algum).
///
/// Um conjunto totalmente vazio casa qualquer texto (útil em monitor de cupom por loja).
#[derive(Debug, Clone, Default)]
pub struct Casamento {
    pub algum: Vec<Termo>,
    pub todos: Vec<Termo>,
    pub nenhum: Vec<Termo>,
}

/// Forma serializável (o que o usuário digita e o banco guarda).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CasamentoCfg {
    #[serde(default)]
    pub algum: Vec<String>,
    #[serde(default)]
    pub todos: Vec<String>,
    #[serde(default)]
    pub nenhum: Vec<String>,
}

impl Casamento {
    pub fn compilar(cfg: &CasamentoCfg) -> Result<Self, ErroTermo> {
        let lista = |v: &[String]| -> Result<Vec<Termo>, ErroTermo> {
            v.iter().filter(|s| !s.trim().is_empty()).map(|s| Termo::parse(s)).collect()
        };
        Ok(Casamento { algum: lista(&cfg.algum)?, todos: lista(&cfg.todos)?, nenhum: lista(&cfg.nenhum)? })
    }

    pub fn casa(&self, texto: &str) -> bool {
        let busca = para_busca(texto);
        let minusculo = sem_acento(texto);
        let tem = |t: &Termo| t.casa(&busca, &minusculo);
        !self.nenhum.iter().any(tem)
            && self.todos.iter().all(tem)
            && (self.algum.is_empty() || self.algum.iter().any(tem))
    }

    pub fn vazio(&self) -> bool {
        self.algum.is_empty() && self.todos.is_empty()
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn cas(algum: &[&str], todos: &[&str], nenhum: &[&str]) -> Casamento {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect();
        Casamento::compilar(&CasamentoCfg { algum: v(algum), todos: v(todos), nenhum: v(nenhum) }).unwrap()
    }

    #[test]
    fn prefixo_e_palavra_inteira() {
        let c = cas(&["game"], &[], &[]);
        assert!(c.casa("Cadeira Gamer barata"));
        assert!(!c.casa("Megagame"));
        let c = cas(&["tv!"], &[], &[]);
        assert!(c.casa("Smart TV 65"));
        assert!(!c.casa("TVBox 4K"));
    }

    #[test]
    fn todos_algum_nenhum() {
        // equivalente ao produtos.json: fraco "Corength|Domyos" + precisa "barra"
        let c = cas(&["corength", "domyos"], &["barra"], &["usad", "recondicionad"]);
        assert!(c.casa("Barra de Porta Domyos 65-95 cm"));
        assert!(!c.casa("Corda Domyos"));
        assert!(!c.casa("Barra Domyos usada"));
        assert!(!c.casa("Barra Domyos recondicionada"));
    }

    #[test]
    fn alternativas_valem_por_um_termo() {
        let c = cas(&[], &["samsung", "windfree|wind free", "9000|9.000"], &["usad|vitrine"]);
        assert!(c.casa("Split Samsung Wind Free 9.000 BTUs"));
        assert!(c.casa("Ar Samsung WindFree 9000"));
        assert!(!c.casa("Smartwatch Samsung Galaxy Watch8"));
        assert!(!c.casa("Samsung WindFree 9000 de vitrine"));
        assert_eq!(Termo::parse(" | ").unwrap_err(), ErroTermo::Vazio);
        // dentro de regex o | continua sendo da regex
        assert!(matches!(Termo::parse("re:porta|portal"), Ok(Termo::Regex { .. })));
    }

    #[test]
    fn acento_e_regex() {
        let c = cas(&["elastico"], &[], &[]);
        assert!(c.casa("Kit de ELÁSTICOS Bravus"));
        let r = Termo::parse(r"re:\b65\s?c7k\b").unwrap();
        let c = Casamento { algum: vec![r], ..Default::default() };
        assert!(c.casa("TV TCL 65 C7K"));
        assert!(c.casa("tcl 65c7k"));
    }

    #[test]
    fn regex_invalida_vira_erro() {
        assert!(matches!(Termo::parse("re:(abc"), Err(ErroTermo::RegexInvalida { .. })));
        assert_eq!(Termo::parse("  !").unwrap_err(), ErroTermo::Vazio);
    }

    #[test]
    fn vazio_casa_tudo() {
        assert!(Casamento::default().casa("qualquer coisa"));
    }
}
