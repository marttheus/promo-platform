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
    /// Número sem fonte não passa: o "menor visto" tem de aparecer numa fonte, senão
    /// vira o menor preço com fonte; e sem duas fontes com preço a confiança não é alta.
    pub fn validar(self) -> Result<PesquisaPreco, ErroPesquisa> {
        let preco_alvo = reais(self.preco_alvo, "preco_alvo")?;
        let menor_ia = self.menor_preco_visto.map(|v| reais(v, "menor_preco_visto")).transpose()?;
        let preco_tipico = self.preco_tipico.map(|v| reais(v, "preco_tipico")).transpose()?;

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

        let com_preco: Vec<Centavos> = fontes.iter().filter_map(|f| f.preco).collect();
        let menor_fontes = com_preco.iter().min().copied();
        // Tolerância de R$ 1 para arredondamento.
        let tem_fonte = |m: Centavos| com_preco.iter().any(|p| (p.0 - m.0).abs() <= 100);
        let mut ressalvas = Vec::new();
        let menor_visto = match menor_ia {
            Some(m) if tem_fonte(m) => Some(m),
            Some(m) => {
                ressalvas.push(format!("menor preço citado ({m}) sem fonte foi descartado"));
                menor_fontes
            }
            None => menor_fontes,
        };
        let mut confianca = self.confianca;
        if confianca == Confianca::Alta && com_preco.len() < 2 {
            confianca = Confianca::Media;
            ressalvas.push("confiança reduzida: menos de duas fontes com preço".into());
        }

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

        let mut justificativa = limpar(&self.justificativa, 1500);
        if !ressalvas.is_empty() {
            justificativa.push_str(&format!(" [verificação: {}]", ressalvas.join("; ")));
        }
        Ok(PesquisaPreco {
            produto: limpar(&self.produto, 200),
            preco_alvo,
            menor_visto,
            preco_tipico,
            confianca,
            justificativa,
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
        b.preco_tipico = Some(200.0); // menor visto (219,99, com fonte) acima do típico
        b.preco_alvo = 199.0;
        assert!(matches!(b.validar(), Err(ErroPesquisa::Incoerente(_))));
    }

    #[test]
    fn menor_visto_sem_fonte_vira_o_menor_com_fonte() {
        // Caso real (2026-12-04): a IA citou R$ 256,49 "dos resultados de busca", sem link.
        let mut b = bruta();
        b.preco_alvo = 254.99;
        b.menor_preco_visto = Some(256.49);
        b.preco_tipico = Some(299.99);
        b.confianca = Confianca::Alta;
        let p = b.validar().unwrap();
        assert_eq!(p.menor_visto, Some(Centavos(21999)));
        assert_eq!(p.confianca, Confianca::Media);
        assert!(p.justificativa.contains("sem fonte foi descartado"));
        assert!(p.justificativa.contains("confiança reduzida"));
    }

    #[test]
    fn url_precisa_de_host_com_ponto() {
        assert!(url_ok("https://www.zoom.com.br/a"));
        assert!(!url_ok("https://localhost/a"));
        assert!(!url_ok("https://a b.com"));
        assert!(!url_ok("ftp://x.com"));
    }
}
