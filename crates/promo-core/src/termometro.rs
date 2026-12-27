//! Termômetro de preço: quão boa é uma oferta em relação ao preço normal do produto.
//! O teto (preço normal) é o `preco_max` do monitor; acima dele não há nível, há silêncio.

use crate::dinheiro::Centavos;
use serde::{Deserialize, Serialize};

/// Do melhor para o pior (a ordem do enum é a ordem de importância).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nivel {
    Pelando,
    Quente,
    Morno,
    /// Preço normal, sem promoção de verdade.
    Frio,
}

impl Nivel {
    pub const TODOS: [Nivel; 4] = [Nivel::Pelando, Nivel::Quente, Nivel::Morno, Nivel::Frio];

    pub fn slug(self) -> &'static str {
        match self {
            Nivel::Pelando => "pelando",
            Nivel::Quente => "quente",
            Nivel::Morno => "morno",
            Nivel::Frio => "frio",
        }
    }

    pub fn de_slug(s: &str) -> Option<Self> {
        Self::TODOS.into_iter().find(|n| n.slug() == s)
    }

    pub fn nome(self) -> &'static str {
        match self {
            Nivel::Pelando => "Pelando",
            Nivel::Quente => "Quente",
            Nivel::Morno => "Morno",
            Nivel::Frio => "Frio",
        }
    }
}

/// Até que preço vale cada nível; entre `morno` e o preço normal é frio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Termometro {
    pub pelando: Centavos,
    pub quente: Centavos,
    pub morno: Centavos,
}

impl Termometro {
    /// As faixas sobem de pelando até o preço normal?
    pub fn coerente(&self, normal: Centavos) -> bool {
        self.pelando.0 > 0 && self.pelando < self.quente && self.quente < self.morno && self.morno < normal
    }

    /// Nível de um preço que já se sabe não passar do normal.
    pub fn nivel(&self, preco: Centavos) -> Nivel {
        if preco <= self.pelando {
            Nivel::Pelando
        } else if preco <= self.quente {
            Nivel::Quente
        } else if preco <= self.morno {
            Nivel::Morno
        } else {
            Nivel::Frio
        }
    }

    /// Faixas iguais entre `piso` (pelando) e o preço normal.
    pub fn entre(piso: Centavos, normal: Centavos) -> Self {
        let faixa = normal.0 - piso.0;
        Termometro {
            pelando: piso,
            quente: Centavos(piso.0 + faixa / 3),
            morno: Centavos(piso.0 + faixa * 2 / 3),
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    const T: Termometro = Termometro { pelando: Centavos(22000), quente: Centavos(25000), morno: Centavos(28000) };

    #[test]
    fn nivel_inclui_o_limite_da_faixa() {
        let casos = [(100, Nivel::Pelando), (22000, Nivel::Pelando), (22001, Nivel::Quente), (25000, Nivel::Quente),
            (28000, Nivel::Morno), (28001, Nivel::Frio)];
        for (preco, nivel) in casos {
            assert_eq!(T.nivel(Centavos(preco)), nivel, "{preco}");
        }
    }

    #[test]
    fn faixas_precisam_subir_ate_o_normal() {
        assert!(T.coerente(Centavos(30000)));
        assert!(!T.coerente(Centavos(28000)));
        assert!(!Termometro { quente: Centavos(21000), ..T }.coerente(Centavos(30000)));
        assert_eq!(Termometro::entre(Centavos(21000), Centavos(30000)).quente, Centavos(24000));
    }

    #[test]
    fn slug_vai_e_volta() {
        assert!(Nivel::TODOS.into_iter().all(|n| Nivel::de_slug(n.slug()) == Some(n)));
        assert!(Nivel::Pelando < Nivel::Frio);
    }
}
