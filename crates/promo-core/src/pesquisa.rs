//! Pesquisa de preço (normal e termômetro) feita pela IA. A resposta da IA é dado não confiável:
//! entra como [`PesquisaBruta`] e só vira [`PesquisaPreco`] depois de validada aqui.

use crate::dinheiro::Centavos;
use crate::termometro::Termometro;
use crate::termos::{Casamento, CasamentoCfg, Termo};
use crate::texto::para_busca;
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

/// Palavras-chave sugeridas, já na sintaxe do monitor (`todos` com alternativas `a|b`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermosSugeridos {
    pub todos: Vec<String>,
    pub nenhum: Vec<String>,
}

/// Pesquisa validada: o que o app grava e mostra.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PesquisaPreco {
    pub produto: String,
    /// Até quanto avisar: o preço normal. Em pesquisas antigas era o "preço-alvo".
    #[serde(alias = "preco_alvo")]
    pub preco_max: Centavos,
    /// `None` só em pesquisas antigas.
    #[serde(default)]
    pub termometro: Option<Termometro>,
    pub menor_visto: Option<Centavos>,
    pub preco_tipico: Option<Centavos>,
    pub confianca: Confianca,
    pub justificativa: String,
    pub fontes: Vec<Fonte>,
    /// `None` em pesquisas antigas ou se as palavras da IA não passaram na conferência.
    #[serde(default)]
    pub termos: Option<TermosSugeridos>,
}

/// Formato pedido à IA (o JSON Schema em `promo-ia` espelha este tipo). Valores em reais.
#[derive(Debug, Clone, Deserialize)]
pub struct PesquisaBruta {
    pub produto: String,
    pub menor_preco_visto: Option<f64>,
    pub preco_tipico: f64,
    #[serde(default)]
    pub termometro: Option<TermometroBruto>,
    pub confianca: Confianca,
    pub justificativa: String,
    #[serde(default)]
    pub fontes: Vec<FonteBruta>,
    /// Cada item é uma característica obrigatória, com suas grafias.
    #[serde(default)]
    pub palavras_obrigatorias: Vec<Vec<String>>,
    #[serde(default)]
    pub palavras_proibidas: Vec<String>,
    /// Títulos de anúncios deste produto que a IA viu: servem para conferir as palavras.
    #[serde(default)]
    pub titulos_exemplo: Vec<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct TermometroBruto {
    pub pelando: f64,
    pub quente: f64,
    pub morno: f64,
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
    #[error("preço inválido: {0}")]
    PrecoInvalido(String),
    #[error("a IA não citou nenhuma fonte com link: sem fonte, a pesquisa não é gravada")]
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

/// Uma palavra da IA na forma que o formulário aceita: sem os separadores da sintaxe
/// (vírgula, barra), sem regex, curta. `None` se não sobra nada.
fn limpar_palavra(s: &str) -> Option<String> {
    let s: String = s.chars().map(|c| if c.is_control() || ",|".contains(c) { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let serve = !s.starts_with("re:") && s.chars().count() <= 40 && para_busca(&s).trim().chars().count() >= 2;
    serve.then_some(s)
}

/// Confere as palavras contra os títulos de anúncio que a própria IA viu. Palavra
/// "obrigatória" que a maioria dos anúncios não traz faria o monitor nunca avisar: sai.
/// Proibida que aparece no produto certo também sai.
fn conferir_termos(
    obrigatorias: &[Vec<String>],
    proibidas: &[String],
    titulos: &[String],
    produto: &str,
) -> Option<TermosSugeridos> {
    let titulos: Vec<&String> = titulos.iter().filter(|t| !t.trim().is_empty()).take(20).collect();
    let casa = |termo: &str, texto: &str| {
        Termo::parse(termo)
            .is_ok_and(|t| Casamento { todos: vec![t], ..Default::default() }.casa(texto))
    };
    let mut grupos: Vec<String> = Vec::new();
    for g in obrigatorias.iter().take(8) {
        let mut grafias: Vec<String> = Vec::new();
        for p in g.iter().filter_map(|p| limpar_palavra(p)).take(8) {
            if !grafias.contains(&p) {
                grafias.push(p);
            }
        }
        let grupo = grafias.join("|");
        if !grupo.is_empty() && !grupos.contains(&grupo) {
            grupos.push(grupo);
        }
    }
    let pedidos = grupos.len();
    if titulos.len() >= 2 {
        grupos.retain(|g| titulos.iter().filter(|t| casa(g, t)).count() * 2 >= titulos.len());
    }
    // Sobrou uma palavra só de várias: ficaria larga demais ("samsung" casa celular e TV).
    if grupos.is_empty() || (pedidos > 1 && grupos.len() == 1) {
        return None;
    }
    let mut nenhum: Vec<String> = Vec::new();
    for p in proibidas.iter().filter_map(|p| limpar_palavra(p)) {
        if !nenhum.contains(&p) && !casa(&p, produto) && !titulos.iter().any(|t| casa(&p, t)) {
            nenhum.push(p);
        }
    }
    nenhum.truncate(20);
    let termos = TermosSugeridos { todos: grupos, nenhum };
    let cfg = CasamentoCfg { todos: termos.todos.clone(), nenhum: termos.nenhum.clone(), ..Default::default() };
    let regra = Casamento::compilar(&cfg).ok()?;
    (titulos.len() < 2 || titulos.iter().any(|t| regra.casa(t))).then_some(termos)
}

/// Confere as faixas da IA; se não prestam, calcula pelo menor preço visto e o normal.
/// "Pelando" nunca fica abaixo do menor preço que já aconteceu: seria um nível impossível.
/// Devolve também a ressalva a mostrar, se mexeu em algo.
fn conferir_termometro(
    bruto: Option<TermometroBruto>,
    menor: Option<Centavos>,
    normal: Centavos,
) -> (Termometro, Option<&'static str>) {
    // Preço que quase não varia: pelando exige ao menos 10% de queda, senão tudo seria pelando.
    let teto_piso = Centavos(normal.0 * 90 / 100);
    let piso = menor.map(|m| m.min(teto_piso));
    let da_ia = bruto.and_then(|b| {
        let v = |x| Centavos::de_f64(x);
        Some(Termometro { pelando: v(b.pelando)?, quente: v(b.quente)?, morno: v(b.morno)? })
    });
    if let Some(t) = da_ia.filter(|t| t.coerente(normal)) {
        match piso {
            Some(p) if t.pelando < p => {
                let subido = Termometro { pelando: p, ..t };
                if subido.coerente(normal) {
                    return (subido, Some("pelando subiu para o menor preço já visto"));
                }
            }
            _ => return (t, None),
        }
    }
    let piso = piso.unwrap_or(Centavos(normal.0 * 75 / 100));
    (Termometro::entre(piso, normal), Some("faixas do termômetro calculadas pelo app"))
}

impl PesquisaBruta {
    /// Fronteira: valores em centavos, fontes só com link http(s), termômetro coerente.
    /// Número sem fonte não passa: o "menor visto" tem de aparecer numa fonte, senão
    /// vira o menor preço com fonte; e sem duas fontes com preço a confiança não é alta.
    pub fn validar(self) -> Result<PesquisaPreco, ErroPesquisa> {
        let termos = conferir_termos(
            &self.palavras_obrigatorias,
            &self.palavras_proibidas,
            &self.titulos_exemplo,
            &self.produto,
        );
        let menor_ia = self.menor_preco_visto.map(|v| reais(v, "menor_preco_visto")).transpose()?;
        let preco_tipico = reais(self.preco_tipico, "preco_tipico")?;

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

        if let Some(m) = menor_visto
            && m > preco_tipico
        {
            return Err(ErroPesquisa::Incoerente(format!("menor visto {m} acima do preço normal {preco_tipico}")));
        }
        let (termometro, ressalva) = conferir_termometro(self.termometro, menor_visto, preco_tipico);
        ressalvas.extend(ressalva.map(String::from));

        let mut justificativa = limpar(&self.justificativa, 1500);
        if !ressalvas.is_empty() {
            justificativa.push_str(&format!(" [verificação: {}]", ressalvas.join("; ")));
        }
        Ok(PesquisaPreco {
            produto: limpar(&self.produto, 200),
            preco_max: preco_tipico,
            termometro: Some(termometro),
            menor_visto,
            preco_tipico: Some(preco_tipico),
            confianca,
            justificativa,
            fontes,
            termos,
        })
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn bruta() -> PesquisaBruta {
        serde_json::from_str(
            r#"{"produto":"Barra de porta Domyos","menor_preco_visto":219.99,"preco_tipico":299,
                "termometro":{"pelando":229.9,"quente":255,"morno":280},"confianca":"media","justificativa":"Mínimo de R$ 219,99 em out/2026.",
                "fontes":[{"url":"https://www.zoom.com.br/x","descricao":"histórico Zoom","preco":219.99,"quando":"out/2026"},
                          {"url":"javascript:alert(1)","descricao":"lixo"},
                          {"url":"https://pelando.com.br/d/1","descricao":"oferta","preco":0.5}]}"#,
        )
        .unwrap()
    }

    fn faixas(pelando: i64, quente: i64, morno: i64) -> Termometro {
        Termometro { pelando: Centavos(pelando), quente: Centavos(quente), morno: Centavos(morno) }
    }

    #[test]
    fn termometro_da_ia_e_corrigido() {
        let normal = Centavos(30000);
        let menor = Some(Centavos(21000));
        let ia = |p, q, m| Some(TermometroBruto { pelando: p, quente: q, morno: m });
        let t = |b, menor| conferir_termometro(b, menor, normal).0;
        // pelando abaixo do menor já visto sobe até ele
        assert_eq!(t(ia(150.0, 240.0, 280.0), menor), faixas(21000, 24000, 28000));
        // faixas impossíveis, fora de ordem, acima do normal, NaN ou ausentes: calculadas
        for b in [ia(150.0, 200.0, 280.0), ia(250.0, 240.0, 280.0), ia(220.0, 240.0, 310.0), ia(f64::NAN, 240.0, 280.0), None] {
            assert_eq!(t(b, menor), faixas(21000, 24000, 27000), "{b:?}");
        }
        assert_eq!(t(None, None), faixas(22500, 25000, 27500));
        // preço que nunca caiu: o normal continua frio
        assert_eq!(t(None, Some(normal)), faixas(27000, 28000, 29000));
    }

    #[test]
    fn pesquisa_antiga_gravada_ainda_abre() {
        let p: PesquisaPreco = serde_json::from_str(
            r#"{"produto":"x","preco_alvo":22990,"menor_visto":null,"preco_tipico":null,"confianca":"baixa","justificativa":"","fontes":[]}"#,
        )
        .unwrap();
        assert_eq!((p.preco_max, p.termometro), (Centavos(22990), None));
    }

    #[test]
    fn valida_e_converte_para_centavos() {
        let p = bruta().validar().unwrap();
        assert_eq!(p.preco_max, Centavos(29900));
        assert_eq!(p.termometro, Some(faixas(22990, 25500, 28000)));
        assert!(!p.justificativa.contains("[verificação"));
        assert_eq!(p.menor_visto, Some(Centavos(21999)));
        assert_eq!(p.preco_tipico, Some(Centavos(29900)));
        assert_eq!(p.confianca, Confianca::Media);
        // link javascript: descartado; preço de centavos na fonte ignorado
        assert_eq!(p.fontes.len(), 2);
        assert_eq!(p.fontes[1].preco, None);
    }

    fn v(x: &[&str]) -> Vec<String> {
        x.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn palavras_sao_conferidas_com_os_titulos_vistos() {
        // Títulos reais do Pelando (2026-12-26): nenhum diz "smart".
        let titulos = v(&[
            "Ar Condiconado Inverter Daikin Ecoswing Gold 9000 Btus Frio 220v R-32",
            "Ar Condicionado Daikin Eco Swing Gold 9.000 BTU/h",
            "Split Daikin EcoSwing Gold 9000 frio",
        ]);
        let obrigatorias = [v(&["Daikin"]), v(&["EcoSwing", "eco swing", "ecoswing"]), v(&["smart"]), v(&["9000", "9.000"])];
        let t = conferir_termos(&obrigatorias, &v(&["usad", "frio", "re:.*", "controle, remoto"]), &titulos, "Daikin").unwrap();
        assert_eq!(t.todos, ["daikin", "ecoswing|eco swing", "9000|9.000"]);
        assert_eq!(t.nenhum, ["usad", "controle remoto"]);
    }

    #[test]
    fn palavras_largas_demais_ou_ausentes_nao_viram_sugestao() {
        let titulos = v(&["Smart TV Samsung", "Samsung Galaxy Buds"]);
        assert_eq!(conferir_termos(&[v(&["samsung"]), v(&["windfree"])], &[], &titulos, "x"), None);
        assert_eq!(bruta().validar().unwrap().termos, None);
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
        b.preco_tipico = f64::NAN;
        assert!(matches!(b.validar(), Err(ErroPesquisa::PrecoInvalido(_))));
        let mut b = bruta();
        b.preco_tipico = 200.0; // menor visto (219,99, com fonte) acima do normal
        assert!(matches!(b.validar(), Err(ErroPesquisa::Incoerente(_))));
    }

    #[test]
    fn menor_visto_sem_fonte_vira_o_menor_com_fonte() {
        // Caso real (2026-12-04): a IA citou R$ 256,49 "dos resultados de busca", sem link.
        let mut b = bruta();
        b.menor_preco_visto = Some(256.49);
        b.preco_tipico = 299.99;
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
