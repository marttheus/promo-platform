//! Monitor: o que o usuário procura e quando avisar. Nada de produto fixo no código.

use crate::analise::Analise;
use crate::dinheiro::Centavos;
use crate::loja::Loja;
use crate::termos::{Casamento, CasamentoCfg, ErroTermo};
use crate::texto::titulo_dedup;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TipoMonitor {
    /// Um produto (ou família de produtos) com preço-alvo e/ou desconto mínimo.
    #[default]
    Produto,
    /// Cupons de certas lojas/assuntos, com valor mínimo.
    Cupom,
}

/// Configuração como o usuário digita e o banco guarda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorCfg {
    #[serde(default)]
    pub id: i64,
    pub nome: String,
    #[serde(default)]
    pub tipo: TipoMonitor,
    #[serde(default = "verdadeiro")]
    pub ativo: bool,
    #[serde(default)]
    pub casamento: CasamentoCfg,
    /// Avisa quando o preço efetivo for até este valor.
    #[serde(default)]
    pub preco_max: Option<Centavos>,
    /// Avisa quando o desconto anunciado (De/Por) for pelo menos isto.
    #[serde(default)]
    pub desconto_min_pct: Option<u8>,
    #[serde(default)]
    pub cupom_min_reais: Option<Centavos>,
    #[serde(default)]
    pub cupom_min_pct: Option<u8>,
    /// Vazio = qualquer loja.
    #[serde(default)]
    pub lojas: Vec<Loja>,
    #[serde(default = "verdadeiro")]
    pub avisar_horario_marcado: bool,
    #[serde(default)]
    pub nota: String,
    /// Monitor de produto: buscar também nas lojas (via Pelando) além dos canais.
    #[serde(default = "verdadeiro")]
    pub buscar_lojas: bool,
    /// Texto da busca nas lojas; vazio = o nome do monitor.
    #[serde(default)]
    pub busca: String,
}

fn verdadeiro() -> bool {
    true
}

impl MonitorCfg {
    /// O que buscar nas lojas, se este monitor busca: só produto, ativo e com a opção ligada.
    /// Sem texto próprio, usa os termos ("todos" + o primeiro de "algum"); regex fica de fora.
    pub fn termo_de_busca(&self) -> Option<String> {
        if self.tipo != TipoMonitor::Produto || !self.ativo || !self.buscar_lojas {
            return None;
        }
        let bruto = if !self.busca.trim().is_empty() {
            self.busca.clone()
        } else {
            let termo = |t: &String| (!t.starts_with("re:")).then(|| t.trim_end_matches('!').to_string());
            let mut partes: Vec<String> = self.casamento.todos.iter().filter_map(termo).collect();
            partes.extend(self.casamento.algum.iter().filter_map(termo).take(1));
            if partes.is_empty() { self.nome.clone() } else { partes.join(" ") }
        };
        // Só letras, números e hífen: "/" e "$" quebram a URL de busca.
        let limpo: String = bruto
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        (!limpo.is_empty()).then(|| limpo.chars().take(100).collect())
    }
}

impl Default for MonitorCfg {
    fn default() -> Self {
        MonitorCfg {
            id: 0,
            nome: String::new(),
            tipo: TipoMonitor::Produto,
            ativo: true,
            casamento: CasamentoCfg::default(),
            preco_max: None,
            desconto_min_pct: None,
            cupom_min_reais: None,
            cupom_min_pct: None,
            lojas: Vec::new(),
            avisar_horario_marcado: true,
            nota: String::new(),
            buscar_lojas: true,
            busca: String::new(),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ErroMonitor {
    #[error("o monitor precisa de um nome")]
    SemNome,
    #[error(transparent)]
    Termo(#[from] ErroTermo),
    #[error("monitor de produto precisa de pelo menos um termo em 'algum' ou 'todos'")]
    ProdutoSemTermos,
    #[error("monitor de produto precisa de preço máximo ou desconto mínimo")]
    ProdutoSemCondicao,
}

/// Monitor validado (termos compilados). Só se constrói por [`Monitor::novo`].
#[derive(Debug, Clone)]
pub struct Monitor {
    cfg: MonitorCfg,
    casamento: Casamento,
}

/// Resultado de um monitor que bateu: vira notificação (se não for repetido).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disparo {
    pub monitor_id: i64,
    /// Mesmo item visto de novo (outra fonte, outro canal) tem a mesma chave.
    pub chave: String,
    /// Preço efetivo (produto) usado para só realertar se cair.
    pub preco: Option<Centavos>,
    pub titulo: String,
    pub motivo: String,
    pub loja: Option<Loja>,
}

impl Monitor {
    pub fn novo(cfg: MonitorCfg) -> Result<Self, ErroMonitor> {
        if cfg.nome.trim().is_empty() {
            return Err(ErroMonitor::SemNome);
        }
        let casamento = Casamento::compilar(&cfg.casamento)?;
        if cfg.tipo == TipoMonitor::Produto {
            if casamento.vazio() {
                return Err(ErroMonitor::ProdutoSemTermos);
            }
            if cfg.preco_max.is_none() && cfg.desconto_min_pct.is_none() {
                return Err(ErroMonitor::ProdutoSemCondicao);
            }
        }
        Ok(Monitor { cfg, casamento })
    }

    pub fn cfg(&self) -> &MonitorCfg {
        &self.cfg
    }

    fn loja_aceita(&self, loja: Option<Loja>) -> bool {
        self.cfg.lojas.is_empty() || loja.is_some_and(|l| self.cfg.lojas.contains(&l))
    }

    /// Decide, só com o texto e a análise, se este monitor dispara. Sem preço = silêncio.
    pub fn avaliar(&self, texto: &str, a: &Analise) -> Option<Disparo> {
        if !self.cfg.ativo || !self.loja_aceita(a.loja) || !self.casamento.casa(texto) {
            return None;
        }
        match self.cfg.tipo {
            TipoMonitor::Produto => self.avaliar_produto(a),
            TipoMonitor::Cupom => self.avaliar_cupom(a),
        }
    }

    fn avaliar_produto(&self, a: &Analise) -> Option<Disparo> {
        let vitrine = a.precos.preco?;
        let (efetivo, com_cupom) = preco_com_cupom(vitrine, a);
        let mut motivos = Vec::new();
        if let Some(max) = self.cfg.preco_max {
            if efetivo > max {
                return None;
            }
            motivos.push(format!("{efetivo} ≤ alvo {max}"));
        }
        if let Some(min) = self.cfg.desconto_min_pct {
            let d = a.precos.desconto_pct()?;
            if d < min {
                return None;
            }
            motivos.push(format!("{d}% de desconto"));
        }
        if let Some(c) = com_cupom {
            motivos.push(format!("vitrine {vitrine} com cupom {c}"));
        }
        let item = a.ids_produto.first().cloned().unwrap_or_else(|| titulo_dedup(&a.titulo));
        Some(Disparo {
            monitor_id: self.cfg.id,
            chave: format!("produto:{item}"),
            preco: Some(efetivo),
            titulo: a.titulo.clone(),
            motivo: motivos.join("; "),
            loja: a.loja,
        })
    }

    fn avaliar_cupom(&self, a: &Analise) -> Option<Disparo> {
        let c = &a.cupom;
        if !c.eh_cupom() {
            return None;
        }
        // Post de produto com "cupom no anúncio" (tem preço e nenhum código) não é cupom geral.
        if c.codigos.is_empty() && a.precos.preco.is_some() {
            return None;
        }
        let tem_limite = self.cfg.cupom_min_reais.is_some() || self.cfg.cupom_min_pct.is_some();
        let por_reais = matches!((self.cfg.cupom_min_reais, c.off_reais), (Some(min), Some(v)) if v >= min);
        let por_pct = matches!((self.cfg.cupom_min_pct, c.off_pct), (Some(min), Some(v)) if v >= min);
        let por_horario = self.cfg.avisar_horario_marcado && c.horario_marcado;
        if tem_limite && !por_reais && !por_pct && !por_horario {
            return None;
        }
        let mut partes = Vec::new();
        if let Some(v) = c.off_reais {
            partes.push(format!("{v} OFF"));
        }
        if let Some(p) = c.off_pct {
            partes.push(format!("{p}% OFF"));
        }
        if let Some(m) = c.minimo {
            partes.push(format!("mínimo {m}"));
        }
        if let Some(t) = c.teto {
            partes.push(format!("limite {t}"));
        }
        if c.horario_marcado {
            partes.push("horário marcado".into());
        }
        if let Some(cartao) = &c.exige_cartao {
            partes.push(format!("exige cartão {cartao}"));
        }
        if !c.codigos.is_empty() {
            partes.push(format!("código {}", c.codigos.join(", ")));
        }
        Some(Disparo {
            monitor_id: self.cfg.id,
            chave: c.chave(a.loja.map(Loja::slug)),
            preco: None,
            titulo: a.titulo.clone(),
            motivo: partes.join(" · "),
            loja: a.loja,
        })
    }
}

/// Preço efetivo aplicando o cupom do próprio post (respeita mínimo e teto).
/// Devolve o efetivo e, se usou cupom, quanto descontou.
fn preco_com_cupom(vitrine: Centavos, a: &Analise) -> (Centavos, Option<Centavos>) {
    let c = &a.cupom;
    if !c.eh_cupom() || c.minimo.is_some_and(|m| vitrine < m) {
        return (vitrine, None);
    }
    let por_reais = c.off_reais.unwrap_or(Centavos::ZERO);
    let por_pct = c
        .off_pct
        .map(|p| {
            let v = Centavos(vitrine.0 * i64::from(p) / 100);
            c.teto.map_or(v, |t| v.min(t))
        })
        .unwrap_or(Centavos::ZERO);
    let desconto = por_reais.max(por_pct);
    if desconto.0 <= 0 || desconto >= vitrine {
        return (vitrine, None);
    }
    (Centavos(vitrine.0 - desconto.0), Some(desconto))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn barra() -> Monitor {
        Monitor::novo(MonitorCfg {
            id: 1,
            nome: "Barra de porta".into(),
            casamento: CasamentoCfg { algum: s(&["corength", "domyos"]), todos: s(&["barra"]), nenhum: s(&["usad"]) },
            preco_max: Some(Centavos::de_reais(240)),
            ..Default::default()
        })
        .unwrap()
    }

    fn avaliar(m: &Monitor, texto: &str) -> Option<Disparo> {
        m.avaliar(texto, &Analise::de(texto, &[]))
    }

    #[test]
    fn validacao_na_fronteira() {
        let base = MonitorCfg { nome: "x".into(), ..Default::default() };
        assert_eq!(Monitor::novo(MonitorCfg { nome: " ".into(), ..base.clone() }).unwrap_err(), ErroMonitor::SemNome);
        assert_eq!(Monitor::novo(base.clone()).unwrap_err(), ErroMonitor::ProdutoSemTermos);
        let com_termo = MonitorCfg { casamento: CasamentoCfg { algum: s(&["tv"]), ..Default::default() }, ..base.clone() };
        assert_eq!(Monitor::novo(com_termo).unwrap_err(), ErroMonitor::ProdutoSemCondicao);
        let regex_ruim = MonitorCfg {
            casamento: CasamentoCfg { algum: s(&["re:("]), ..Default::default() },
            preco_max: Some(Centavos(1)),
            ..base
        };
        assert!(matches!(Monitor::novo(regex_ruim), Err(ErroMonitor::Termo(_))));
    }

    #[test]
    fn produto_abaixo_do_alvo_dispara() {
        let d = avaliar(&barra(), "Barra de Porta Domyos 65-95cm\nDe R$ 299,99 por R$ 229,90").unwrap();
        assert_eq!(d.preco, Some(Centavos(22990)));
        assert!(d.motivo.contains("R$ 229,90 ≤ alvo R$ 240,00"), "{}", d.motivo);
    }

    #[test]
    fn silencio_quando_nao_bate() {
        assert!(avaliar(&barra(), "Barra de Porta Domyos por R$ 279,90").is_none());
        assert!(avaliar(&barra(), "Barra de Porta Domyos (sem preço no post)").is_none());
        assert!(avaliar(&barra(), "Barra Domyos usada R$ 100").is_none());
        // valor do cupom não é preço: antes o Python alertava R$ 199 aqui
        assert!(avaliar(&barra(), "Barra Domyos R$ 50 OFF acima de R$ 199").is_none());
    }

    #[test]
    fn cupom_do_post_entra_no_preco_efetivo() {
        let d = avaliar(&barra(), "Barra de Porta Domyos R$ 279,90\nUse o cupom BARRA50: R$ 50 OFF").unwrap();
        assert_eq!(d.preco, Some(Centavos(22990)));
        assert!(d.motivo.contains("com cupom R$ 50,00"));
        // cupom com mínimo acima do preço não vale
        assert!(avaliar(&barra(), "Barra Domyos R$ 279,90\nCupom BARRA50 R$ 50 OFF acima de R$ 500").is_none());
    }

    #[test]
    fn filtro_de_loja() {
        let mut cfg = barra().cfg().clone();
        cfg.lojas = vec![Loja::Decathlon];
        let m = Monitor::novo(cfg).unwrap();
        let t = "Barra Domyos por R$ 200";
        assert!(m.avaliar(t, &Analise::de(t, &["https://www.decathlon.com.br/x".into()])).is_some());
        assert!(m.avaliar(t, &Analise::de(t, &["https://www.amazon.com.br/x".into()])).is_none());
        assert!(m.avaliar(t, &Analise::de(t, &[])).is_none());
    }

    #[test]
    fn monitor_de_cupom() {
        let m = Monitor::novo(MonitorCfg {
            id: 2,
            nome: "Cupons grandes ML".into(),
            tipo: TipoMonitor::Cupom,
            lojas: vec![Loja::MercadoLivre],
            cupom_min_reais: Some(Centavos::de_reais(150)),
            cupom_min_pct: Some(15),
            ..Default::default()
        })
        .unwrap();
        let d = avaliar(&m, "Cupom Mercado Livre: R$ 250 OFF acima de R$ 1.399\nUse o Cupom:\nNKLCAN79").unwrap();
        assert_eq!(d.chave, "cupom:NKLCAN79");
        assert!(d.motivo.contains("R$ 250,00 OFF") && d.motivo.contains("mínimo R$ 1.399,00"), "{}", d.motivo);
        assert!(avaliar(&m, "Cupom Mercado Livre: R$ 20 OFF\nUse o Cupom:\nPEQUENO20").is_none());
        assert!(avaliar(&m, "Cupom Magalu: R$ 500 OFF\nINFLUBLACK500").is_none());
        assert!(avaliar(&m, "Cupom Mercado Livre 20% OFF\nVFMELI").is_some());
        assert!(avaliar(&m, "Mercado Livre: cupom relâmpago liberado às 18:30").is_some());
        // produto com "cupom no anúncio" e preço, sem código: não é cupom geral
        assert!(avaliar(&m, "TOALHAS KARSTEN MUITO BARATAS
R$ 89,90
Aplique o cupom de 30% OFF no anúncio
Mercado Livre").is_none());
    }
}
