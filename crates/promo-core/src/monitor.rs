//! Monitor: o que o usuário procura e quando avisar. Nada de produto fixo no código.

use crate::analise::Analise;
use crate::cupom::{DetalheCodigo, chave_de_codigos};
use crate::dinheiro::Centavos;
use crate::loja::Loja;
use crate::termometro::{Nivel, Termometro};
use crate::termos::{Casamento, CasamentoCfg, ErroTermo};
use crate::texto::titulo_dedup;
use crate::titulo::{RegraTitulo, busca_curta};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TipoMonitor {
    /// Um produto (ou família de produtos) com preço máximo e/ou desconto mínimo.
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
    /// Em monitor de produto, sem "algum" nem "todos" vale o título ([`RegraTitulo`]).
    #[serde(default)]
    pub casamento: CasamentoCfg,
    /// Avisa quando o preço efetivo for até este valor. Com termômetro, é o preço normal.
    #[serde(default)]
    pub preco_max: Option<Centavos>,
    /// Classifica o alerta (pelando, quente, morno, frio); não muda o que avisa.
    #[serde(default)]
    pub termometro: Option<Termometro>,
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
    /// Sem texto próprio, usa os termos ("todos" + o primeiro de "algum"); regex fica de fora
    /// e, de um termo com alternativas, vai a primeira.
    pub fn termo_de_busca(&self) -> Option<String> {
        if self.tipo != TipoMonitor::Produto || !self.ativo || !self.buscar_lojas {
            return None;
        }
        let bruto = if !self.busca.trim().is_empty() {
            self.busca.clone()
        } else {
            let termo = |t: &String| (!t.starts_with("re:")).then(|| {
                t.split('|').next().unwrap_or_default().trim().trim_end_matches('!').to_string()
            });
            let mut partes: Vec<String> = self.casamento.todos.iter().filter_map(termo).collect();
            partes.extend(self.casamento.algum.iter().filter_map(termo).take(1));
            if partes.is_empty() { self.nome.clone() } else { partes.join(" ") }
        };
        limpar_busca(&bruto)
    }

    /// Quando o monitor busca pelo título e o título inteiro não acha nada: busca mais curta.
    /// O filtro do monitor continua o mesmo, só entra mais oferta para filtrar.
    pub fn busca_reserva(&self) -> Option<String> {
        let c = &self.casamento;
        if !self.busca.trim().is_empty() || !c.algum.is_empty() || !c.todos.is_empty() {
            return None;
        }
        let principal = self.termo_de_busca()?;
        limpar_busca(&busca_curta(&self.nome)?).filter(|b| !b.eq_ignore_ascii_case(&principal))
    }
}

/// Só letras, números e hífen: "/" e "$" quebram a URL de busca.
fn limpar_busca(bruto: &str) -> Option<String> {
    let limpo: String = bruto
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!limpo.is_empty()).then(|| limpo.chars().take(100).collect())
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
            termometro: None,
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
    #[error("o título não diz o que procurar: escreva o produto ou preencha as palavras-chave")]
    ProdutoSemTermos,
    #[error("monitor de produto precisa de preço máximo ou desconto mínimo")]
    ProdutoSemCondicao,
    #[error("termômetro: os valores precisam subir de pelando para quente, morno e preço normal")]
    TermometroIncoerente,
}

/// Monitor validado (termos compilados). Só se constrói por [`Monitor::novo`].
#[derive(Debug, Clone)]
pub struct Monitor {
    cfg: MonitorCfg,
    casamento: Casamento,
    /// Só quando não há termos: a regra vem do título.
    titulo: Option<RegraTitulo>,
}

/// Resultado de um monitor que bateu: vira notificação (se não for repetido).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disparo {
    pub monitor_id: i64,
    /// Mesmo item visto de novo (outra fonte, outro canal) tem a mesma chave.
    pub chave: String,
    /// Preço efetivo (produto) usado para só realertar se cair.
    pub preco: Option<Centavos>,
    /// Só em monitor de produto com termômetro.
    pub nivel: Option<Nivel>,
    pub titulo: String,
    pub motivo: String,
    pub loja: Option<Loja>,
    /// Condições do(s) cupom(ns): valor, mínimo, limite, categoria, app, Prime, validade...
    pub condicoes: Vec<String>,
}

impl Monitor {
    pub fn novo(cfg: MonitorCfg) -> Result<Self, ErroMonitor> {
        if cfg.nome.trim().is_empty() {
            return Err(ErroMonitor::SemNome);
        }
        let casamento = Casamento::compilar(&cfg.casamento)?;
        let mut titulo = None;
        if cfg.tipo == TipoMonitor::Produto {
            if casamento.vazio() {
                titulo = Some(RegraTitulo::de(&cfg.nome).ok_or(ErroMonitor::ProdutoSemTermos)?);
            }
            if cfg.preco_max.is_none() && cfg.desconto_min_pct.is_none() {
                return Err(ErroMonitor::ProdutoSemCondicao);
            }
            if let Some(t) = &cfg.termometro
                && !cfg.preco_max.is_some_and(|normal| t.coerente(normal))
            {
                return Err(ErroMonitor::TermometroIncoerente);
            }
        }
        Ok(Monitor { cfg, casamento, titulo })
    }

    pub fn cfg(&self) -> &MonitorCfg {
        &self.cfg
    }

    fn loja_aceita(&self, loja: Option<Loja>) -> bool {
        self.cfg.lojas.is_empty() || loja.is_some_and(|l| self.cfg.lojas.contains(&l))
    }

    fn casa(&self, texto: &str) -> bool {
        self.casamento.casa(texto) && self.titulo.as_ref().is_none_or(|t| t.casa(texto))
    }

    /// Decide, só com o texto e a análise, se este monitor dispara. Sem preço = silêncio.
    pub fn avaliar(&self, texto: &str, a: &Analise) -> Option<Disparo> {
        if !self.cfg.ativo || !self.loja_aceita(a.loja) || !self.casa(texto) {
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
        let mut nivel = None;
        if let Some(max) = self.cfg.preco_max {
            if efetivo > max {
                return None;
            }
            nivel = self.cfg.termometro.map(|t| t.nivel(efetivo));
            motivos.push(match (nivel, (max.0 - efetivo.0) * 100 / max.0.max(1)) {
                (None, _) => format!("{efetivo} ≤ máximo {max}"),
                (Some(_), 0) => format!("no preço normal ({max})"),
                (Some(_), p) => format!("{p}% abaixo do normal ({max})"),
            });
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
        let mut condicoes: Vec<String> = Vec::new();
        if a.cupom.eh_cupom() {
            condicoes.extend(a.cupom.detalhes.iter().flat_map(linhas_do_codigo).map(|l| format!("cupom {l}")));
            condicoes.extend(a.cupom.condicoes.iter().cloned());
        }
        Some(Disparo {
            monitor_id: self.cfg.id,
            chave: format!("produto:{item}"),
            preco: Some(efetivo),
            nivel,
            titulo: a.titulo.clone(),
            motivo: motivos.join("; "),
            loja: a.loja,
            condicoes,
        })
    }

    /// Os limites de valor do monitor (R$ ou %) aceitam este cupom? Sem limite, aceita.
    fn valor_basta(&self, d: &DetalheCodigo) -> bool {
        let tem_limite = self.cfg.cupom_min_reais.is_some() || self.cfg.cupom_min_pct.is_some();
        let por_reais = matches!((self.cfg.cupom_min_reais, d.off_reais), (Some(min), Some(v)) if v >= min);
        let por_pct = matches!((self.cfg.cupom_min_pct, d.off_pct), (Some(min), Some(v)) if v >= min);
        !tem_limite || por_reais || por_pct
    }

    fn avaliar_cupom(&self, a: &Analise) -> Option<Disparo> {
        let c = &a.cupom;
        if !c.eh_cupom() {
            return None;
        }
        let produto = a.eh_oferta_de_produto();
        let por_horario = self.cfg.avisar_horario_marcado && c.horario_marcado;
        if c.codigos.is_empty() {
            // Post de produto com "cupom no anúncio" (tem preço e nenhum código) não é cupom geral.
            if produto {
                return None;
            }
            let d = c.como_detalhe();
            if !self.valor_basta(&d) && !por_horario {
                return None;
            }
            let mut motivo = vec![d.resumo()];
            if c.horario_marcado {
                motivo.push("horário marcado".into());
            }
            return Some(Disparo {
                monitor_id: self.cfg.id,
                chave: c.chave(a.loja.map(Loja::slug)),
                preco: None,
                nivel: None,
                titulo: a.titulo.clone(),
                motivo: motivo.join(" · "),
                loja: a.loja,
                condicoes: c.condicoes.clone(),
            });
        }

        // Um a um: num "Listão" só entram os códigos que passam no limite do monitor.
        // Sem valor no post (cupom citado numa oferta de produto, ainda não conferido), só
        // entra se o monitor não tem limite ou se o código já apareceu em várias ofertas.
        let aceitos: Vec<&DetalheCodigo> = c
            .detalhes
            .iter()
            .filter(|d| {
                por_horario
                    || if d.tem_valor() {
                        self.valor_basta(d)
                    } else {
                        self.valor_basta(&DetalheCodigo::default()) || d.visto_em_ofertas >= MIN_OFERTAS_SEM_VALOR
                    }
            })
            .collect();
        if aceitos.is_empty() {
            return None;
        }
        let codigos: Vec<&str> = aceitos.iter().map(|d| d.codigo.as_str()).collect();
        let mut motivo = Vec::new();
        if produto {
            motivo.push(format!("visto na oferta “{}”", a.titulo));
        }
        match aceitos.as_slice() {
            [d] => motivo.push(d.resumo()),
            v => motivo.push(format!("{} cupons", v.len())),
        }
        if c.horario_marcado {
            motivo.push("horário marcado".into());
        }
        let titulo = if produto || a.titulo.is_empty() {
            format!("Cupom {}", codigos.join(" / "))
        } else {
            a.titulo.clone()
        };
        let mut condicoes: Vec<String> = aceitos.iter().copied().flat_map(linhas_do_codigo).collect();
        condicoes.extend(c.condicoes.iter().cloned());
        Some(Disparo {
            monitor_id: self.cfg.id,
            chave: chave_de_codigos(codigos.iter().copied()),
            preco: None,
            nivel: None,
            titulo,
            motivo: motivo.join(" · "),
            loja: a.loja,
            condicoes,
        })
    }
}

/// Código sem valor no post entra num monitor com limite se já apareceu em pelo menos
/// tantas ofertas diferentes: cupom de loja/categoria, não de um anúncio só.
pub const MIN_OFERTAS_SEM_VALOR: u32 = 2;

/// "CODIGO: 10% OFF · mínimo R$ 199,00" e, quando cabe, de onde veio o valor.
fn linhas_do_codigo(d: &DetalheCodigo) -> Vec<String> {
    let mut v = vec![format!("{}: {}", d.codigo, d.resumo())];
    if let Some(onde) = &d.conferido_em {
        v.push(format!("{}: valor conferido no post do cupom ({onde})", d.codigo));
    } else if !d.tem_valor() {
        let vezes = match d.visto_em_ofertas {
            0 | 1 => "só nesta oferta".to_string(),
            n => format!("visto em {n} ofertas"),
        };
        v.push(format!("{}: ainda não conferido, {vezes}", d.codigo));
    }
    v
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
    fn so_com_o_titulo_acha_o_produto_certo() {
        let cfg = MonitorCfg {
            id: 4,
            nome: "Samsung WindFree Pro Energy 9000".into(),
            casamento: CasamentoCfg { nenhum: s(&["usad"]), ..Default::default() },
            preco_max: Some(Centavos::de_reais(2299)),
            ..Default::default()
        };
        let m = Monitor::novo(cfg.clone()).unwrap();
        assert!(avaliar(&m, "Ar Condicionado Samsung WindFree Pro Energy 9000 BTU\nR$ 2.199").is_some());
        assert!(avaliar(&m, "Ar Condicionado Samsung WindFree Pro Energy 9000 BTU usado\nR$ 1.199").is_none());
        assert!(avaliar(&m, "Smartwatch Samsung Galaxy Watch8 44mm Branco\nR$ 869").is_none());
        assert_eq!(cfg.termo_de_busca().as_deref(), Some("Samsung WindFree Pro Energy 9000"));
        assert_eq!(cfg.busca_reserva().as_deref(), Some("Samsung WindFree 9000"));
        // com termos ou busca própria não há reserva; das alternativas vai a primeira
        let com_termos = MonitorCfg {
            casamento: CasamentoCfg { todos: s(&["samsung", "windfree|wind free", "9000|9.000"]), ..Default::default() },
            ..cfg.clone()
        };
        assert_eq!(com_termos.termo_de_busca().as_deref(), Some("samsung windfree 9000"));
        assert_eq!(com_termos.busca_reserva(), None);
        assert_eq!(MonitorCfg { busca: "split samsung".into(), ..cfg }.busca_reserva(), None);
    }

    #[test]
    fn produto_abaixo_do_alvo_dispara() {
        let d = avaliar(&barra(), "Barra de Porta Domyos 65-95cm\nDe R$ 299,99 por R$ 229,90").unwrap();
        assert_eq!(d.preco, Some(Centavos(22990)));
        assert!(d.motivo.contains("R$ 229,90 ≤ máximo R$ 240,00"), "{}", d.motivo);
    }

    #[test]
    fn termometro_classifica_ate_o_preco_normal() {
        let com = |t: Option<Termometro>, normal: Option<i64>| {
            Monitor::novo(MonitorCfg { preco_max: normal.map(Centavos::de_reais), termometro: t, ..barra().cfg().clone() })
        };
        let r = Centavos::de_reais;
        let t = Termometro { pelando: r(220), quente: r(250), morno: r(280) };
        let m = com(Some(t), Some(300)).unwrap();
        let ver = |preco: &str| avaliar(&m, &format!("Barra de Porta Domyos por R$ {preco}"));
        for (preco, nivel) in [("210", Nivel::Pelando), ("249,90", Nivel::Quente), ("279", Nivel::Morno), ("300", Nivel::Frio)] {
            assert_eq!(ver(preco).unwrap().nivel, Some(nivel), "{preco}");
        }
        assert_eq!(ver("210").unwrap().motivo, "30% abaixo do normal (R$ 300,00)");
        assert_eq!(ver("300").unwrap().motivo, "no preço normal (R$ 300,00)");
        // "metade do dobro": desconto grande no anúncio, mas acima do normal = silêncio
        assert!(avaliar(&m, "Barra de Porta Domyos De R$ 700 por R$ 350").is_none());
        // o cupom do post conta para o nível
        let d = avaliar(&m, "Barra de Porta Domyos R$ 260\nUse o cupom BARRA50: R$ 50 OFF").unwrap();
        assert_eq!(d.nivel, Some(Nivel::Pelando));
        assert_eq!(com(Some(t), Some(270)).unwrap_err(), ErroMonitor::TermometroIncoerente);
        // sem o preço normal não há teto, mesmo com desconto mínimo
        let sem_teto = MonitorCfg { preco_max: None, desconto_min_pct: Some(10), ..m.cfg().clone() };
        assert_eq!(Monitor::novo(sem_teto).unwrap_err(), ErroMonitor::TermometroIncoerente);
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

    fn cupons_ml(min_reais: Option<i64>, min_pct: Option<u8>) -> Monitor {
        Monitor::novo(MonitorCfg {
            id: 3,
            nome: "Cupons ML".into(),
            tipo: TipoMonitor::Cupom,
            lojas: vec![Loja::MercadoLivre],
            cupom_min_reais: min_reais.map(Centavos::de_reais),
            cupom_min_pct: min_pct,
            ..Default::default()
        })
        .unwrap()
    }

    const OFERTA_COM_CUPOM: &str = "Purificador De Agua Eletronico PE15P Preto - Electrolux | De R$699,90 Por R$ 462,85 (no Pix)\n\n☝️ Use o Cupom: PROMOTECHCASA\n🚛 Frete Grátis (Consultar CEP)";

    fn analise_ml(t: &str) -> Analise {
        Analise::de(t, &["https://meli.la/x".into()])
    }

    #[test]
    fn cupom_dentro_de_oferta_de_produto() {
        // monitor sem limite: avisa, dizendo que ainda não foi conferido
        let d = cupons_ml(None, None).avaliar(OFERTA_COM_CUPOM, &analise_ml(OFERTA_COM_CUPOM)).unwrap();
        assert_eq!(d.titulo, "Cupom PROMOTECHCASA");
        assert_eq!(d.chave, "cupom:PROMOTECHCASA");
        assert!(d.motivo.starts_with("visto na oferta “Purificador"), "{}", d.motivo);
        assert_eq!(d.condicoes, ["PROMOTECHCASA: valor não informado", "PROMOTECHCASA: ainda não conferido, só nesta oferta"]);

        // com limite: sem valor e visto numa oferta só, silêncio
        let m = cupons_ml(Some(50), Some(10));
        let mut a = analise_ml(OFERTA_COM_CUPOM);
        assert!(m.avaliar(OFERTA_COM_CUPOM, &a).is_none());
        // visto em várias ofertas: cupom de categoria, avisa mesmo sem valor
        a.cupom.detalhes[0].visto_em_ofertas = 3;
        let d = m.avaliar(OFERTA_COM_CUPOM, &a).unwrap();
        assert!(d.condicoes.contains(&"PROMOTECHCASA: ainda não conferido, visto em 3 ofertas".to_string()), "{:?}", d.condicoes);
        // conferido num post do cupom (o motor completa): vale o limite do monitor
        a.cupom.detalhes[0].visto_em_ofertas = 1;
        a.cupom.detalhes[0].off_pct = Some(10);
        a.cupom.detalhes[0].teto = Some(Centavos::de_reais(150));
        a.cupom.detalhes[0].conferido_em = Some("@focandoeletro, 04/12 18:10".into());
        let d = m.avaliar(OFERTA_COM_CUPOM, &a).unwrap();
        assert_eq!(
            d.condicoes[..2],
            ["PROMOTECHCASA: 10% OFF · limite R$ 150,00", "PROMOTECHCASA: valor conferido no post do cupom (@focandoeletro, 04/12 18:10)"]
        );
        a.cupom.detalhes[0].off_pct = Some(5);
        assert!(m.avaliar(OFERTA_COM_CUPOM, &a).is_none(), "5% não passa no limite de 10%");
    }

    #[test]
    fn listao_so_com_os_codigos_que_passam() {
        let t = "Listão Cupom Mercado Livre  #anúncio\n\nR$100 OFF em 999: MELIQJ\nR$20 OFF em 119: WJMELI\n\n-Categorias:\n12% OFF (Brinquedos): MUNDOINFANTIL";
        let d = cupons_ml(Some(50), Some(10)).avaliar(t, &analise_ml(t)).unwrap();
        assert_eq!(d.chave, "cupom:MELIQJ|MUNDOINFANTIL");
        assert_eq!(d.motivo, "2 cupons");
        assert_eq!(d.condicoes, ["MELIQJ: R$ 100,00 OFF · mínimo R$ 999,00", "MUNDOINFANTIL: 12% OFF · Brinquedos"]);
    }

    #[test]
    fn oferta_de_produto_lista_as_condicoes_do_cupom() {
        let t = "Barra de Porta Domyos R$ 279,90\nUse o cupom BARRA50: R$ 50 OFF só no app";
        let d = avaliar(&barra(), t).unwrap();
        assert_eq!(d.condicoes, ["cupom BARRA50: R$ 50,00 OFF", "só no app"]);
    }
}
