//! Pesquisa de preço-alvo feita pela IA. A resposta da IA é dado não confiável:
//! entra como [`PesquisaBruta`] e só vira [`PesquisaPreco`] depois de validada aqui.

use crate::dinheiro::Centavos;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confianca {
    Baixa,
    Media,
    Alta,
}

impl Confianca {
    pub fn nome(self) -> &'static str {
        match self {
            Confianca::Baixa => "baixa",
            Confianca::Media => "média",
            Confianca::Alta => "alta",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fonte {
    pub url: String,
    pub descricao: String,
    pub preco: Option<Centavos>,
    /// Quando o preço foi visto, como a fonte diz (texto livre, ex.: "nov/2026").
    pub quando: Option<String>,
}

/// Pesquisa validada: o que o app grava e mostra.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PesquisaPreco {
    pub produto: String,
    pub preco_alvo: Centavos,
    pub menor_visto: Option<Centavos>,
    pub preco_tipico: Option<Centavos>,
    pub confianca: Confianca,
    pub justificativa: String,
    pub fontes: Vec<Fonte>,
}

/// Formato pedido à IA (o JSON Schema em `promo-ia` espelha este tipo). Valores em reais.
#[derive(Debug, Clone, Deserialize)]
pub struct PesquisaBruta {
    pub produto: String,
    pub preco_alvo: f64,
    pub menor_preco_visto: Option<f64>,
    pub preco_tipico: Option<f64>,
    pub confianca: Confianca,
    pub justificativa: String,
    #[serde(default)]
    pub fontes: Vec<FonteBruta>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FonteBruta {
    pub url: String,
    #[serde(default)]
    pub descricao: String,
    pub preco: Option<f64>,
    pub quando: Option<String>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ErroPesquisa {
    #[error("preço-alvo inválido: {0}")]
    PrecoInvalido(String),
    #[error("a IA não citou nenhuma fonte com link: sem fonte, o alvo não é gravado")]
    SemFonte,
    #[error("valores incoerentes: {0}")]
    Incoerente(String),
}

fn reais(v: f64, campo: &str) -> Result<Centavos, ErroPesquisa> {
    Centavos::de_f64(v)
        .filter(|c| c.0 >= 100)
        .ok_or_else(|| ErroPesquisa::PrecoInvalido(format!("{campo} = {v}")))
}

fn url_ok(u: &str) -> bool {
    (u.starts_with("https://") || u.starts_with("http://"))
        && u.len() <= 2000
        && !u.chars().any(|c| c.is_whitespace() || c.is_control())
        && u.split("://").nth(1).is_some_and(|resto| resto.split('/').next().is_some_and(|h| h.contains('.')))
}

fn limpar(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().trim().to_string()
}

impl PesquisaBruta {
    /// Fronteira: valores em centavos, fontes só com link http(s), alvo coerente.
    pub fn validar(self) -> Result<PesquisaPreco, ErroPesquisa> {
        let preco_alvo = reais(self.preco_alvo, "preco_alvo")?;
        let menor_visto = self.menor_preco_visto.map(|v| reais(v, "menor_preco_visto")).transpose()?;
        let preco_tipico = self.preco_tipico.map(|v| reais(v, "preco_tipico")).transpose()?;

        if let (Some(m), Some(t)) = (menor_visto, preco_tipico)
            && m > t
        {
            return Err(ErroPesquisa::Incoerente(format!("menor visto {m} acima do típico {t}")));
        }
        if let Some(t) = preco_tipico
            && preco_alvo > t
        {
            return Err(ErroPesquisa::Incoerente(format!("alvo {preco_alvo} acima do preço típico {t}")));
        }
        // Alvo muito abaixo do menor preço já visto não vai acontecer: provavelmente erro de leitura.
        if let Some(m) = menor_visto
            && preco_alvo.0 * 2 < m.0
        {
            return Err(ErroPesquisa::Incoerente(format!("alvo {preco_alvo} menos da metade do menor visto {m}")));
        }

        let fontes: Vec<Fonte> = self
            .fontes
            .into_iter()
            .filter(|f| url_ok(f.url.trim()))
            .map(|f| Fonte {
                url: f.url.trim().to_string(),
                descricao: limpar(&f.descricao, 200),
                preco: f.preco.and_then(Centavos::de_f64).filter(|c| c.0 >= 100),
                quando: f.quando.map(|q| limpar(&q, 40)).filter(|q| !q.is_empty()),
            })
            .take(10)
            .collect();
        if fontes.is_empty() {
            return Err(ErroPesquisa::SemFonte);
        }

        Ok(PesquisaPreco {
            produto: limpar(&self.produto, 200),
            preco_alvo,
            menor_visto,
            preco_tipico,
            confianca: self.confianca,
            justificativa: limpar(&self.justificativa, 1500),
            fontes,
        })
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn bruta() -> PesquisaBruta {
        serde_json::from_str(
            r#"{"produto":"Barra de porta Domyos","preco_alvo":229.9,"menor_preco_visto":219.99,
                "preco_tipico":299,"confianca":"media","justificativa":"Mínimo de R$ 219,99 em out/2026.",
                "fontes":[{"url":"https://www.zoom.com.br/x","descricao":"histórico Zoom","preco":219.99,"quando":"out/2026"},
                          {"url":"javascript:alert(1)","descricao":"lixo"},
                          {"url":"https://pelando.com.br/d/1","descricao":"oferta","preco":0.5}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn valida_e_converte_para_centavos() {
        let p = bruta().validar().unwrap();
        assert_eq!(p.preco_alvo, Centavos(22990));
        assert_eq!(p.menor_visto, Some(Centavos(21999)));
        assert_eq!(p.preco_tipico, Some(Centavos(29900)));
        assert_eq!(p.confianca, Confianca::Media);
        // link javascript: descartado; preço de centavos na fonte ignorado
        assert_eq!(p.fontes.len(), 2);
        assert_eq!(p.fontes[1].preco, None);
    }

    #[test]
    fn sem_fonte_nao_grava() {
        let mut b = bruta();
        b.fontes.retain(|f| f.url.starts_with("javascript"));
        assert_eq!(b.validar(), Err(ErroPesquisa::SemFonte));
    }

    #[test]
    fn recusa_incoerencias() {
        let mut b = bruta();
        b.preco_alvo = 350.0;
        assert!(matches!(b.validar(), Err(ErroPesquisa::Incoerente(_))));
        let mut b = bruta();
        b.preco_alvo = 90.0;
        assert!(matches!(b.validar(), Err(ErroPesquisa::Incoerente(_))));
        let mut b = bruta();
        b.preco_alvo = f64::NAN;
        assert!(matches!(b.validar(), Err(ErroPesquisa::PrecoInvalido(_))));
        let mut b = bruta();
        b.menor_preco_visto = Some(400.0);
        assert!(matches!(b.validar(), Err(ErroPesquisa::Incoerente(_))));
    }

    #[test]
    fn url_precisa_de_host_com_ponto() {
        assert!(url_ok("https://www.zoom.com.br/a"));
        assert!(!url_ok("https://localhost/a"));
        assert!(!url_ok("https://a b.com"));
        assert!(!url_ok("ftp://x.com"));
    }
}
