//! Motor de varredura: lê as fontes, avalia os monitores e grava só o que é novo.
//! Usado pela CLI (`promo scan`) e pelo app de bandeja.

use chrono::{DateTime, Duration, Utc};
use promo_core::{Analise, Disparo, Monitor};
use promo_fontes::{Canal, Cliente, PostTelegram, ler_canal, telegram::ErroTelegram};
use promo_store::{Alerta, Contexto, ErroStore, Store};

/// Na primeira leitura de um canal (sem cursor) só entra o que saiu nesta janela.
pub const JANELA_PRIMEIRA_LEITURA: Duration = Duration::minutes(30);
/// Fonte que respondeu 403/429/503 descansa este tempo.
pub const DESCANSO_BLOQUEIO: Duration = Duration::minutes(15);

#[derive(Debug, Clone, Copy)]
pub struct Opcoes {
    /// Não grava nada (nem cursor, nem alerta): só mostra o que aconteceria.
    pub dry_run: bool,
    /// Ignora o cursor e olha a janela inteira (equivalente ao TG_FRESH).
    pub fresh: bool,
    pub janela: Duration,
}

impl Default for Opcoes {
    fn default() -> Self {
        Opcoes { dry_run: false, fresh: false, janela: JANELA_PRIMEIRA_LEITURA }
    }
}

/// Um monitor que bateu num post.
#[derive(Debug, Clone)]
pub struct Achado {
    pub disparo: Disparo,
    pub link: String,
    pub origem: String,
    pub texto: String,
    /// `None` em dry-run ou quando repetido; `Some` quando virou alerta gravado.
    pub alerta: Option<Alerta>,
    pub repetido: bool,
}

#[derive(Debug, Default)]
pub struct Relatorio {
    pub canais_ok: Vec<String>,
    pub falhas: Vec<(String, String)>,
    pub pulados: Vec<String>,
    pub posts_novos: usize,
    pub achados: Vec<Achado>,
    /// Em dry-run nada é gravado; isto evita listar o mesmo item duas vezes na mesma rodada.
    vistos_na_rodada: std::collections::HashSet<(i64, String)>,
}

impl Relatorio {
    pub fn alertas_novos(&self) -> impl Iterator<Item = &Achado> {
        self.achados.iter().filter(|a| !a.repetido)
    }

    pub fn resumo(&self) -> String {
        format!(
            "canais ok {}/{} | falhas {:?} | descansando {:?} | posts novos {} | achados {} (novos {})",
            self.canais_ok.len(),
            self.canais_ok.len() + self.falhas.len() + self.pulados.len(),
            self.falhas,
            self.pulados,
            self.posts_novos,
            self.achados.len(),
            self.alertas_novos().count()
        )
    }
}

/// Lê todos os canais ativos em paralelo e processa os posts novos.
pub fn varrer_telegram(store: &Store, cliente: &Cliente, agora: DateTime<Utc>, op: Opcoes) -> Result<Relatorio, ErroStore> {
    let monitores = store.monitores_ativos()?;
    let mut rel = Relatorio::default();
    let mut alvos: Vec<(Canal, Option<i64>)> = Vec::new();
    for c in store.listar_canais()?.into_iter().filter(|c| c.ativo) {
        if c.descanso_ate.is_some_and(|d| d > agora) {
            rel.pulados.push(c.nome);
            continue;
        }
        match Canal::parse(&c.nome) {
            Ok(canal) => alvos.push((canal, c.ultimo_post)),
            Err(e) => rel.falhas.push((c.nome, e.to_string())),
        }
    }

    type Leitura = (Canal, Option<i64>, Result<Vec<PostTelegram>, ErroTelegram>);
    let lidos: Vec<Leitura> = std::thread::scope(|s| {
        let tarefas: Vec<_> = alvos
            .into_iter()
            .map(|(canal, cursor)| {
                s.spawn(move || {
                    let r = ler_canal(cliente, &canal);
                    (canal, cursor, r)
                })
            })
            .collect();
        tarefas.into_iter().map(|t| t.join().expect("thread de leitura não entra em pânico")).collect()
    });

    for (canal, cursor, resultado) in lidos {
        match resultado {
            Ok(posts) => {
                processar_posts(store, &canal, cursor, &posts, &monitores, agora, op, &mut rel)?;
                rel.canais_ok.push(canal.nome().to_string());
            }
            Err(e) => {
                let descanso = matches!(&e, ErroTelegram::Http(h) if h.bloqueio()).then(|| agora + DESCANSO_BLOQUEIO);
                if !op.dry_run {
                    store.registrar_erro(canal.nome(), &e.to_string(), descanso, agora)?;
                }
                rel.falhas.push((canal.nome().to_string(), e.to_string()));
            }
        }
    }
    Ok(rel)
}

/// Parte determinística (testável com fixture): filtra posts novos, avalia e grava.
#[allow(clippy::too_many_arguments)]
pub fn processar_posts(
    store: &Store,
    canal: &Canal,
    cursor: Option<i64>,
    posts: &[PostTelegram],
    monitores: &[Monitor],
    agora: DateTime<Utc>,
    op: Opcoes,
    rel: &mut Relatorio,
) -> Result<(), ErroStore> {
    let cursor = if op.fresh { None } else { cursor };
    let novos = posts.iter().filter(|p| match cursor {
        Some(c) => p.num > c,
        None => p.data.is_some_and(|d| d >= agora - op.janela),
    });
    for p in novos {
        rel.posts_novos += 1;
        let analise = Analise::de(&p.texto, &p.links);
        for m in monitores {
            let Some(d) = m.avaliar(&p.texto, &analise) else { continue };
            let link = p.links.first().cloned().unwrap_or_else(|| p.url.clone());
            let origem = format!("{canal} {}", p.url);
            let (alerta, repetido) = if op.dry_run {
                let ja_nesta = !rel.vistos_na_rodada.insert((d.monitor_id, d.chave.clone()));
                (None, ja_nesta || store.ja_alertado(&d, agora)?)
            } else {
                let ctx = Contexto { link: &link, origem: &origem, texto: &p.texto, agora };
                let a = store.registrar_se_novo(&d, &ctx)?;
                let repetido = a.is_none();
                (a, repetido)
            };
            rel.achados.push(Achado { disparo: d, link, origem, texto: p.texto.clone(), alerta, repetido });
        }
    }
    if !op.dry_run
        && let Some(ultimo) = posts.iter().map(|p| p.num).max()
    {
        store.registrar_leitura(canal.nome(), ultimo, agora)?;
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;
    use promo_core::{Centavos, Loja, MonitorCfg, TipoMonitor, termos::CasamentoCfg};

    fn agora() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-04T15:20:00Z").unwrap().with_timezone(&Utc)
    }

    fn post(num: i64, min_atras: i64, texto: &str) -> PostTelegram {
        PostTelegram {
            canal_pagina: "canal".into(),
            num,
            url: format!("https://t.me/canal/{num}"),
            data: Some(agora() - Duration::minutes(min_atras)),
            texto: texto.into(),
            links: vec!["https://meli.la/abc".into()],
        }
    }

    fn store_com_monitores() -> (Store, Vec<Monitor>) {
        let s = Store::em_memoria().unwrap();
        s.adicionar_canal("canal").unwrap();
        s.salvar_monitor(
            &MonitorCfg {
                nome: "Cupons ML".into(),
                tipo: TipoMonitor::Cupom,
                lojas: vec![Loja::MercadoLivre],
                cupom_min_reais: Some(Centavos::de_reais(100)),
                cupom_min_pct: Some(15),
                ..Default::default()
            },
            agora(),
        )
        .unwrap();
        s.salvar_monitor(
            &MonitorCfg {
                nome: "Barra".into(),
                casamento: CasamentoCfg { algum: vec!["domyos".into()], todos: vec!["barra".into()], ..Default::default() },
                preco_max: Some(Centavos::de_reais(240)),
                ..Default::default()
            },
            agora(),
        )
        .unwrap();
        let m = s.monitores_ativos().unwrap();
        (s, m)
    }

    fn posts() -> Vec<PostTelegram> {
        vec![
            post(1, 120, "Cupom Mercado Livre R$ 300 OFF\nVELHO300"), // fora da janela na 1ª leitura
            post(2, 10, "Cupom Mercado Livre: R$ 250 OFF acima de R$ 1.399\nUse o Cupom:\nNKLCAN79"),
            post(3, 5, "Barra de Porta Domyos De R$ 299 por R$ 229,90"),
            post(4, 4, "Fone qualquer R$ 99"),
        ]
    }

    #[test]
    fn primeira_leitura_usa_janela_e_grava_alertas() {
        let (s, m) = store_com_monitores();
        let canal = Canal::parse("canal").unwrap();
        let mut rel = Relatorio::default();
        processar_posts(&s, &canal, None, &posts(), &m, agora(), Opcoes::default(), &mut rel).unwrap();
        assert_eq!(rel.posts_novos, 3);
        let chaves: Vec<_> = rel.alertas_novos().map(|a| a.disparo.chave.as_str()).collect();
        assert_eq!(chaves, ["cupom:NKLCAN79", "produto:barra de porta domyos de r 299 por r 229 90"]);
        assert_eq!(s.listar_canais().unwrap()[0].ultimo_post, Some(4));
        assert_eq!(s.alertas_recentes(10).unwrap().len(), 2);
    }

    #[test]
    fn rodar_duas_vezes_nao_duplica() {
        let (s, m) = store_com_monitores();
        let canal = Canal::parse("canal").unwrap();
        let mut rel = Relatorio::default();
        processar_posts(&s, &canal, None, &posts(), &m, agora(), Opcoes::default(), &mut rel).unwrap();
        // segunda rodada: com cursor não há post novo
        let cursor = s.listar_canais().unwrap()[0].ultimo_post;
        let mut rel2 = Relatorio::default();
        processar_posts(&s, &canal, cursor, &posts(), &m, agora(), Opcoes::default(), &mut rel2).unwrap();
        assert_eq!(rel2.posts_novos, 0);
        // mesmo forçando (--fresh), os achados vêm marcados como repetidos e nada é gravado de novo
        let mut rel3 = Relatorio::default();
        let op = Opcoes { fresh: true, ..Default::default() };
        processar_posts(&s, &canal, cursor, &posts(), &m, agora(), op, &mut rel3).unwrap();
        assert_eq!(rel3.achados.len(), 2);
        assert_eq!(rel3.alertas_novos().count(), 0);
        assert_eq!(s.alertas_recentes(10).unwrap().len(), 2);
    }

    #[test]
    fn dry_run_nao_grava_nada() {
        let (s, m) = store_com_monitores();
        let canal = Canal::parse("canal").unwrap();
        let mut rel = Relatorio::default();
        let op = Opcoes { dry_run: true, ..Default::default() };
        processar_posts(&s, &canal, None, &posts(), &m, agora(), op, &mut rel).unwrap();
        assert_eq!(rel.alertas_novos().count(), 2);
        assert!(s.alertas_recentes(10).unwrap().is_empty());
        // o mesmo cupom em outro canal na mesma rodada aparece como repetido
        let outro = Canal::parse("outro").unwrap();
        processar_posts(&s, &outro, None, &posts()[1..2], &m, agora(), op, &mut rel).unwrap();
        assert_eq!(rel.alertas_novos().count(), 2);
        assert_eq!(s.listar_canais().unwrap()[0].ultimo_post, None);
    }

    #[test]
    fn mesmo_cupom_em_dois_canais_alerta_uma_vez() {
        let (s, m) = store_com_monitores();
        s.adicionar_canal("outro").unwrap();
        let mut rel = Relatorio::default();
        for nome in ["canal", "outro"] {
            let canal = Canal::parse(nome).unwrap();
            processar_posts(&s, &canal, None, &posts()[1..2], &m, agora(), Opcoes::default(), &mut rel).unwrap();
        }
        assert_eq!(rel.achados.len(), 2);
        assert_eq!(rel.alertas_novos().count(), 1);
    }
}
