//! Motor de varredura: lê as fontes, avalia os monitores e grava só o que é novo.
//! Usado pela CLI (`promo scan`) e pelo app de bandeja.

use chrono::{DateTime, Duration, Utc};
use promo_core::{Analise, Disparo, Monitor};
use promo_core::preco::PrecoTexto;
use promo_core::{Loja, texto::titulo_dedup};
use promo_fontes::{Canal, Cliente, Leitura, OfertaPelando, PostTelegram, Recuperacao, ler_canal_recuperando, pelando, telegram::ErroTelegram};
use promo_store::{Alerta, Contexto, ErroStore, Store};

/// Na primeira leitura de um canal (sem cursor) só entra o que saiu nesta janela.
pub const JANELA_PRIMEIRA_LEITURA: Duration = Duration::minutes(30);
/// App fechado ou PC desligado: ao voltar, cada canal é lido para trás até o último post já
/// visto, mas no máximo até esta idade: depois de 12h os cupons dos canais já expiraram.
pub const JANELA_RECUPERACAO: Duration = Duration::hours(12);
/// Teto de páginas por canal na recuperação (~20 posts por página): ~300 posts, folga
/// para 12h até nos canais mais movimentados.
pub const MAX_PAGINAS_RECUPERACAO: usize = 15;
/// Pausa entre uma página e outra do mesmo canal.
pub const PAUSA_ENTRE_PAGINAS: std::time::Duration = std::time::Duration::from_millis(800);
/// Post publicado há mais que isto quando foi lido conta como recuperado (não é da rodada normal).
pub const ATRASO_RECUPERADO: Duration = Duration::minutes(20);
/// Fonte que respondeu 403/429/503 descansa este tempo.
pub const DESCANSO_BLOQUEIO: Duration = Duration::minutes(15);

/// Na busca nas lojas, oferta publicada há mais que isto é ignorada.
pub const IDADE_MAXIMA_BUSCA: Duration = Duration::days(7);
/// Pausa entre uma busca e outra, para não pesar no site.
pub const PAUSA_ENTRE_BUSCAS: std::time::Duration = std::time::Duration::from_millis(1500);
/// Teto de buscas por rodada.
pub const MAX_BUSCAS_POR_RODADA: usize = 20;
const CHAVE_DESCANSO_PELANDO: &str = "descanso_pelando";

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
    /// Quando a fonte publicou (se diz).
    pub publicado_em: Option<DateTime<Utc>>,
}

impl Achado {
    /// Publicado bem antes da leitura: veio da recuperação do período offline.
    pub fn recuperado(&self, agora: DateTime<Utc>) -> bool {
        self.publicado_em.is_some_and(|p| agora - p > ATRASO_RECUPERADO)
    }
}

#[derive(Debug, Default)]
pub struct Relatorio {
    pub canais_ok: Vec<String>,
    pub falhas: Vec<(String, String)>,
    pub pulados: Vec<String>,
    pub posts_novos: usize,
    /// Posts novos que já tinham mais de [`ATRASO_RECUPERADO`]: saíram com o app fora do ar.
    pub posts_recuperados: usize,
    /// Páginas antigas lidas para recuperar o período offline.
    pub paginas_extras: usize,
    /// Canais em que a recuperação parou antes do último post visto (posts perdidos).
    pub lacunas: Vec<String>,
    /// Nenhum monitor ativo: nada foi lido.
    pub sem_monitores: bool,
    pub achados: Vec<Achado>,
    /// Em dry-run nada é gravado; isto evita listar o mesmo item duas vezes na mesma rodada.
    vistos_na_rodada: std::collections::HashSet<(i64, String)>,
}

impl Relatorio {
    pub fn alertas_novos(&self) -> impl Iterator<Item = &Achado> {
        self.achados.iter().filter(|a| !a.repetido)
    }

    pub fn resumo(&self) -> String {
        if self.sem_monitores {
            return "nenhum monitor ativo: nada lido".into();
        }
        let mut r = format!(
            "canais ok {}/{} | falhas {:?} | descansando {:?} | posts novos {} | achados {} (novos {})",
            self.canais_ok.len(),
            self.canais_ok.len() + self.falhas.len() + self.pulados.len(),
            self.falhas,
            self.pulados,
            self.posts_novos,
            self.achados.len(),
            self.alertas_novos().count()
        );
        if self.posts_recuperados > 0 {
            r.push_str(&format!(
                " | recuperados do período offline {} ({} páginas antigas)",
                self.posts_recuperados, self.paginas_extras
            ));
        }
        if !self.lacunas.is_empty() {
            r.push_str(&format!(" | recuperação incompleta em {:?}", self.lacunas));
        }
        r
    }
}

/// Lê todos os canais ativos em paralelo e processa os posts novos.
pub fn varrer_telegram(store: &Store, cliente: &Cliente, agora: DateTime<Utc>, op: Opcoes) -> Result<Relatorio, ErroStore> {
    let monitores = store.monitores_ativos()?;
    let mut rel = Relatorio::default();
    // Sem monitor ativo não há o que avisar: não lê canal nenhum, nem avança o cursor.
    // Quando um monitor for criado, a próxima rodada recupera o que saiu (até 12h).
    if monitores.is_empty() {
        rel.sem_monitores = true;
        return Ok(rel);
    }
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

    type Lido = (Canal, Option<i64>, Result<Leitura, ErroTelegram>);
    let lidos: Vec<Lido> = std::thread::scope(|s| {
        let tarefas: Vec<_> = alvos
            .into_iter()
            .map(|(canal, cursor)| {
                s.spawn(move || {
                    let r = Recuperacao {
                        cursor: if op.fresh { None } else { cursor },
                        limite: agora - JANELA_RECUPERACAO,
                        max_paginas: MAX_PAGINAS_RECUPERACAO,
                        pausa: PAUSA_ENTRE_PAGINAS,
                    };
                    let l = ler_canal_recuperando(cliente, &canal, r);
                    (canal, cursor, l)
                })
            })
            .collect();
        tarefas.into_iter().map(|t| t.join().expect("thread de leitura não entra em pânico")).collect()
    });

    for (canal, cursor, resultado) in lidos {
        match resultado {
            Ok(leitura) => {
                rel.paginas_extras += leitura.paginas.saturating_sub(1);
                if leitura.lacuna {
                    let porque = leitura.erro_parcial.as_deref().unwrap_or("limite de páginas");
                    rel.lacunas.push(format!("{canal} ({porque})"));
                }
                processar_posts(store, &canal, cursor, &leitura.posts, &monitores, agora, op, &mut rel)?;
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
        // Com cursor: tudo depois dele, até a idade máxima da recuperação.
        Some(c) => p.num > c && p.data.is_none_or(|d| d >= agora - JANELA_RECUPERACAO),
        None => p.data.is_some_and(|d| d >= agora - op.janela),
    });
    for p in novos {
        rel.posts_novos += 1;
        if p.data.is_some_and(|d| agora - d > ATRASO_RECUPERADO) {
            rel.posts_recuperados += 1;
        }
        let link = p.links.first().cloned().unwrap_or_else(|| p.url.clone());
        let mut analise = Analise::de(&p.texto, &p.links);
        conferir_cupons(store, &mut analise, &canal.to_string(), &link, p.data.unwrap_or(agora), op)?;
        for m in monitores {
            let Some(d) = m.avaliar(&p.texto, &analise) else { continue };
            let origem = format!("{canal} {}", p.url);
            let (alerta, repetido) = if op.dry_run {
                let ja_nesta = !rel.vistos_na_rodada.insert((d.monitor_id, d.chave.clone()));
                (None, ja_nesta || store.ja_alertado(&d, agora)?)
            } else {
                let ctx = Contexto { link: &link, origem: &origem, texto: &p.texto, agora, publicado_em: p.data };
                let a = store.registrar_se_novo(&d, &ctx)?;
                let repetido = a.is_none();
                (a, repetido)
            };
            rel.achados.push(Achado {
                disparo: d,
                link: link.clone(),
                origem,
                texto: p.texto.clone(),
                alerta,
                repetido,
                publicado_em: p.data,
            });
        }
    }
    if !op.dry_run
        && let Some(ultimo) = posts.iter().map(|p| p.num).max()
    {
        store.registrar_leitura(canal.nome(), ultimo, agora)?;
    }
    Ok(())
}

/// Cruza os códigos do post com os cupons já vistos e anota este post:
/// - post do próprio cupom com valor: guarda valor e condições (fica "conferido");
/// - oferta de produto citando o código: conta a oferta e, se o post não diz o valor,
///   completa com o que foi conferido antes (e diz onde).
///
/// Em dry-run só lê.
pub fn conferir_cupons(
    store: &Store,
    a: &mut Analise,
    origem: &str,
    link: &str,
    quando: DateTime<Utc>,
    op: Opcoes,
) -> Result<(), ErroStore> {
    if a.cupom.detalhes.is_empty() {
        return Ok(());
    }
    let produto = a.eh_oferta_de_produto();
    let loja = a.loja.map(Loja::slug);
    let oferta = a.ids_produto.first().cloned().unwrap_or_else(|| titulo_dedup(&a.titulo));
    let condicoes_post = a.cupom.condicoes.clone();
    for d in &mut a.cupom.detalhes {
        if !op.dry_run {
            if produto {
                store.registrar_cupom_em_oferta(&d.codigo, loja, &oferta, &a.titulo, link, quando)?;
            } else if d.tem_valor() {
                let mut com_condicoes = d.clone();
                for c in &condicoes_post {
                    if !com_condicoes.condicoes.contains(c) {
                        com_condicoes.condicoes.push(c.clone());
                    }
                }
                store.registrar_cupom_conferido(&com_condicoes, loja, origem, quando)?;
            } else {
                store.registrar_cupom_visto(&d.codigo, loja, quando)?;
            }
        }
        let Some(conhecido) = store.cupom(&d.codigo)? else {
            d.visto_em_ofertas = u32::from(produto);
            continue;
        };
        let ja_contada = conhecido.ofertas.len() as u32;
        d.visto_em_ofertas = if op.dry_run && produto { ja_contada + 1 } else { ja_contada };
        if !d.tem_valor()
            && conhecido.detalhe.tem_valor()
            && let Some(em) = conhecido.conferido_em
        {
            d.completar(&conhecido.detalhe);
            let onde = conhecido.conferido_origem.as_deref().unwrap_or("outro post");
            d.conferido_em = Some(format!("{onde}, {}", em.with_timezone(&chrono::Local).format("%d/%m %H:%M")));
        }
    }
    Ok(())
}

// ---------- busca nas lojas (via Pelando) ----------

/// Converte uma oferta da busca em análise, sem reinterpretar o texto: preço e loja
/// vêm dos campos do card; os termos do monitor casam com o título.
pub fn analise_de_oferta(o: &OfertaPelando) -> Analise {
    Analise {
        titulo: o.titulo.clone(),
        precos: PrecoTexto { preco: o.preco, antigo: None },
        cupom: Default::default(),
        loja: o.loja.as_deref().and_then(Loja::de_texto),
        ids_produto: vec![format!("pelando:{}", o.id)],
    }
}

/// Avalia as ofertas de uma busca contra o monitor que pediu a busca.
pub fn processar_ofertas(
    store: &Store,
    monitor: &Monitor,
    ofertas: &[OfertaPelando],
    agora: DateTime<Utc>,
    op: Opcoes,
    rel: &mut Relatorio,
) -> Result<(), ErroStore> {
    let recentes = ofertas.iter().filter(|o| {
        o.ativa && o.idade_min.is_none_or(|m| m <= IDADE_MAXIMA_BUSCA.num_minutes())
    });
    for o in recentes {
        rel.posts_novos += 1;
        let analise = analise_de_oferta(o);
        let Some(mut d) = monitor.avaliar(&o.titulo, &analise) else { continue };
        // Mesma oferta repostada no Pelando com outro id: dedupe pelo título.
        d.chave = format!("produto:{}", titulo_dedup(&o.titulo));
        let origem = format!("Pelando {}", o.url);
        let (alerta, repetido) = if op.dry_run {
            let ja_nesta = !rel.vistos_na_rodada.insert((d.monitor_id, d.chave.clone()));
            (None, ja_nesta || store.ja_alertado(&d, agora)?)
        } else {
            let texto = format!("{}\n{} · {}", o.titulo, o.selo, o.loja.as_deref().unwrap_or("loja não informada"));
            let ctx = Contexto { link: &o.url, origem: &origem, texto: &texto, agora, publicado_em: None };
            let a = store.registrar_se_novo(&d, &ctx)?;
            let repetido = a.is_none();
            (a, repetido)
        };
        // Sem `publicado_em`: oferta achada por busca não é "do período offline", mesmo antiga.
        rel.achados.push(Achado { disparo: d, link: o.url.clone(), origem, texto: o.titulo.clone(), alerta, repetido, publicado_em: None });
    }
    Ok(())
}

/// Uma busca por monitor de produto que tem a opção ligada. Respeita descanso após bloqueio.
pub fn varrer_buscas(store: &Store, cliente: &Cliente, agora: DateTime<Utc>, op: Opcoes) -> Result<Relatorio, ErroStore> {
    let mut rel = Relatorio::default();
    let descanso = store
        .config(CHAVE_DESCANSO_PELANDO)?
        .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
        .map(|d| d.with_timezone(&Utc));
    if descanso.is_some_and(|d| d > agora) {
        rel.pulados.push("pelando".into());
        return Ok(rel);
    }
    let monitores: Vec<(Monitor, String)> = store
        .monitores_ativos()?
        .into_iter()
        .filter_map(|m| m.cfg().termo_de_busca().map(|t| (m, t)))
        .take(MAX_BUSCAS_POR_RODADA)
        .collect();
    for (i, (m, termo)) in monitores.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(PAUSA_ENTRE_BUSCAS);
        }
        let mut resultado = pelando::buscar(cliente, termo);
        // O Pelando exige todas as palavras: título comprido pode não achar nada.
        if let (Ok(v), Some(curta)) = (&resultado, m.cfg().busca_reserva())
            && v.is_empty()
        {
            std::thread::sleep(PAUSA_ENTRE_BUSCAS);
            resultado = pelando::buscar(cliente, &curta);
        }
        match resultado {
            Ok(ofertas) => {
                processar_ofertas(store, m, &ofertas, agora, op, &mut rel)?;
                rel.canais_ok.push(format!("pelando:{termo}"));
            }
            Err(e) => {
                rel.falhas.push((format!("pelando:{termo}"), e.to_string()));
                if e.bloqueio() {
                    if !op.dry_run {
                        store.definir_config(CHAVE_DESCANSO_PELANDO, &(agora + DESCANSO_BLOQUEIO).to_rfc3339())?;
                    }
                    break;
                }
            }
        }
    }
    Ok(rel)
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
    fn sem_monitor_ativo_nao_le_nada() {
        let s = Store::em_memoria().unwrap();
        s.adicionar_canal("canal").unwrap();
        let cfg = MonitorCfg { nome: "Cupons".into(), tipo: TipoMonitor::Cupom, ativo: false, ..Default::default() };
        s.salvar_monitor(&cfg, agora()).unwrap();
        // Se tentasse ler, o canal apareceria em `canais_ok` ou em `falhas`.
        let rel = varrer_telegram(&s, &Cliente::new(std::time::Duration::from_millis(1)), agora(), Opcoes::default()).unwrap();
        assert!(rel.sem_monitores);
        assert!(rel.canais_ok.is_empty() && rel.falhas.is_empty());
        assert_eq!(rel.resumo(), "nenhum monitor ativo: nada lido");
        assert_eq!(s.listar_canais().unwrap()[0].ultimo_post, None, "cursor não anda");
        let busca = varrer_buscas(&s, &Cliente::new(std::time::Duration::from_millis(1)), agora(), Opcoes::default()).unwrap();
        assert!(busca.canais_ok.is_empty() && busca.falhas.is_empty());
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

    #[test]
    fn volta_do_periodo_offline_ate_12h() {
        let (s, m) = store_com_monitores();
        let canal = Canal::parse("canal").unwrap();
        s.registrar_leitura("canal", 10, agora() - Duration::days(1)).unwrap();
        let posts = vec![
            post(11, 13 * 60, "Cupom Mercado Livre: R$ 300 OFF\nUse o Cupom:\nVELHO300"), // 13h: passou da janela
            post(12, 10 * 60, "Cupom Mercado Livre: R$ 250 OFF acima de R$ 1.399\nUse o Cupom:\nNKLCAN79"), // 10h
            post(13, 2, "Barra de Porta Domyos De R$ 299 por R$ 229,90"),
        ];
        let mut rel = Relatorio::default();
        processar_posts(&s, &canal, Some(10), &posts, &m, agora(), Opcoes::default(), &mut rel).unwrap();
        assert_eq!(rel.posts_novos, 2);
        assert_eq!(rel.posts_recuperados, 1);
        assert!(rel.resumo().contains("recuperados do período offline 1"), "{}", rel.resumo());
        let novos: Vec<_> = rel.alertas_novos().collect();
        assert_eq!(novos.len(), 2);
        assert!(novos[0].recuperado(agora()));
        assert!(!novos[1].recuperado(agora()));
        let gravado = &s.alertas_recentes(10).unwrap()[1];
        assert_eq!(gravado.publicado_em, Some(agora() - Duration::hours(10)));
        assert_eq!(gravado.criado_em, agora());
    }

    #[test]
    fn cupom_em_oferta_de_produto_e_conferido_com_o_post_do_cupom() {
        let (s, m) = store_com_monitores();
        let canal = Canal::parse("canal").unwrap();
        let posts = vec![
            post(1, 20, "🔥 Cupom Mercado Livre: 20% OFF acima de R$ 129 (Limite: R$ 50) em Lojas Oficiais\n\n☝️ Use o Cupom: VFMELI"),
            post(2, 10, "Power Bank Samsung 20.000mAh\n🔥 R$ 183 no PIX\n🏷 Cupom: VFMELI"),
            post(3, 9, "Purificador Ibbl\n🔥 R$ 618 no PIX\n🏷 Cupom: PROMOTECHCASA"),
            post(4, 8, "Microondas Electrolux 36L\n🔥 R$ 656 no PIX\n🏷 Cupom: PROMOTECHCASA"),
        ];
        let mut rel = Relatorio::default();
        processar_posts(&s, &canal, None, &posts, &m, agora(), Opcoes::default(), &mut rel).unwrap();

        // VFMELI: conferido no post 1 (20%, passa no mínimo de 15% do monitor); a oferta do
        // post 2 é o mesmo cupom e não alerta de novo
        let vf = s.cupom("VFMELI").unwrap().unwrap();
        assert_eq!(vf.detalhe.off_pct, Some(20));
        assert_eq!(vf.detalhe.teto, Some(Centavos::de_reais(50)));
        assert!(vf.detalhe.condicoes.contains(&"só em lojas oficiais".to_string()), "{:?}", vf.detalhe.condicoes);
        assert_eq!(vf.conferido_origem.as_deref(), Some("@canal"));
        assert_eq!(vf.ofertas.len(), 1);
        let cupons: Vec<_> = rel.achados.iter().filter(|a| a.disparo.chave == "cupom:VFMELI").collect();
        assert_eq!(cupons.len(), 2);
        assert!(!cupons[0].repetido && cupons[1].repetido);
        assert!(
            cupons[1].disparo.condicoes.iter().any(|c| c.starts_with("VFMELI: valor conferido no post do cupom (@canal, ")),
            "{:?}",
            cupons[1].disparo.condicoes
        );

        // PROMOTECHCASA: sem valor em lugar nenhum; na 1ª oferta o monitor (com limite) fica
        // quieto, na 2ª oferta diferente já é cupom de categoria e avisa
        let ptc: Vec<_> = rel.alertas_novos().filter(|a| a.disparo.chave == "cupom:PROMOTECHCASA").collect();
        assert_eq!(ptc.len(), 1);
        assert!(ptc[0].disparo.motivo.contains("Microondas"), "{}", ptc[0].disparo.motivo);
        assert!(ptc[0].disparo.condicoes.contains(&"PROMOTECHCASA: ainda não conferido, visto em 2 ofertas".to_string()));
        assert_eq!(s.cupom("PROMOTECHCASA").unwrap().unwrap().ofertas.len(), 2);
    }

    #[test]
    fn dry_run_confere_cupom_sem_gravar() {
        let (s, m) = store_com_monitores();
        let canal = Canal::parse("canal").unwrap();
        let mut rel = Relatorio::default();
        let op = Opcoes { dry_run: true, ..Default::default() };
        processar_posts(&s, &canal, None, &[post(1, 5, "Purificador Ibbl\n🔥 R$ 618 no PIX\n🏷 Cupom: PROMOTECHCASA")], &m, agora(), op, &mut rel).unwrap();
        assert!(s.cupom("PROMOTECHCASA").unwrap().is_none());
    }

    fn oferta(id: &str, titulo: &str, preco: i64, loja: &str, idade: i64, ativa: bool) -> OfertaPelando {
        OfertaPelando {
            id: id.into(),
            titulo: titulo.into(),
            url: format!("https://www.pelando.com.br/d/{id}"),
            preco: Some(Centavos(preco)),
            selo: format!("R${}", preco / 100),
            loja: Some(loja.into()),
            idade_min: Some(idade),
            ativa,
        }
    }

    fn monitor_airfryer() -> (Store, Monitor) {
        let s = Store::em_memoria().unwrap();
        s.salvar_monitor(
            &MonitorCfg {
                nome: "Air fryer grande".into(),
                casamento: CasamentoCfg {
                    algum: vec!["air fryer".into(), "airfryer".into()],
                    nenhum: vec!["papel".into(), "forma".into()],
                    ..Default::default()
                },
                preco_max: Some(Centavos::de_reais(300)),
                lojas: vec![Loja::Amazon, Loja::MercadoLivre],
                ..Default::default()
            },
            agora(),
        )
        .unwrap();
        let m = s.monitores_ativos().unwrap().remove(0);
        (s, m)
    }

    #[test]
    fn busca_aplica_as_mesmas_regras_do_monitor() {
        let (s, m) = monitor_airfryer();
        let ofertas = vec![
            oferta("a", "Air Fryer Dako Inox 1700W", 22700, "Mercado Livre", 55, true), // bate
            oferta("b", "Air Fryer Mondial 12L", 39900, "Magalu", 60, true),            // loja fora
            oferta("c", "Air Fryer Philco 9,5L", 31400, "Amazon", 60, true),            // caro
            oferta("d", "Papel Descartável Air Fryer", 2000, "Amazon", 60, true),       // termo proibido
            oferta("e", "Air Fryer Britânia 4,2L", 17500, "Amazon", 60, false),        // expirada
            oferta("f", "Air Fryer Elgin 4,2L", 18900, "Amazon", 20000, true),         // velha
        ];
        let mut rel = Relatorio::default();
        processar_ofertas(&s, &m, &ofertas, agora(), Opcoes::default(), &mut rel).unwrap();
        let novos: Vec<_> = rel.alertas_novos().map(|a| a.disparo.titulo.as_str()).collect();
        assert_eq!(novos, ["Air Fryer Dako Inox 1700W"]);
        assert_eq!(s.alertas_recentes(10).unwrap()[0].link, "https://www.pelando.com.br/d/a");
        // a mesma busca de novo não alerta outra vez
        let mut rel2 = Relatorio::default();
        processar_ofertas(&s, &m, &ofertas, agora(), Opcoes::default(), &mut rel2).unwrap();
        assert_eq!(rel2.alertas_novos().count(), 0);
        // se o preço cair, alerta de novo
        let mais_barata = vec![oferta("g", "Air Fryer Dako Inox 1700W", 19900, "Mercado Livre", 5, true)];
        let mut rel3 = Relatorio::default();
        processar_ofertas(&s, &m, &mais_barata, agora(), Opcoes::default(), &mut rel3).unwrap();
        assert_eq!(rel3.alertas_novos().count(), 1);
    }

    #[test]
    fn so_monitor_de_produto_com_opcao_ligada_busca() {
        let mut cfg = MonitorCfg { nome: "Purificador até R$ 700".into(), ..Default::default() };
        assert_eq!(cfg.termo_de_busca().as_deref(), Some("Purificador até R 700"));
        cfg.casamento = CasamentoCfg {
            algum: vec!["corength".into(), "domyos".into()],
            todos: vec!["barra".into(), "re:porta|portal".into()],
            ..Default::default()
        };
        assert_eq!(cfg.termo_de_busca().as_deref(), Some("barra corength"));
        cfg.busca = " barra/domyos ".into();
        assert_eq!(cfg.termo_de_busca().as_deref(), Some("barra domyos"));
        cfg.buscar_lojas = false;
        assert_eq!(cfg.termo_de_busca(), None);
        let cupom = MonitorCfg { nome: "Cupons".into(), tipo: TipoMonitor::Cupom, ..Default::default() };
        assert_eq!(cupom.termo_de_busca(), None);
    }

    #[test]
    fn fixture_real_do_pelando_passa_pelo_motor() {
        let html = include_str!("../../promo-fontes/tests/fixtures/pelando/busca_airfryer.html");
        let ofertas = promo_fontes::pelando::ler_busca(html);
        let (s, m) = monitor_airfryer();
        let mut rel = Relatorio::default();
        processar_ofertas(&s, &m, &ofertas, agora(), Opcoes { dry_run: true, ..Default::default() }, &mut rel).unwrap();
        // todas as que bateram respeitam loja e preço máximo, e nada foi gravado no dry-run
        assert!(!rel.achados.is_empty());
        for a in &rel.achados {
            assert!(matches!(a.disparo.loja, Some(Loja::Amazon | Loja::MercadoLivre)), "{:?}", a.disparo);
            assert!(a.disparo.preco.unwrap() <= Centavos::de_reais(300));
            assert!(!a.disparo.titulo.to_lowercase().contains("papel"));
        }
        assert!(s.alertas_recentes(10).unwrap().is_empty());
    }
}
