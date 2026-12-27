//! `promo`: linha de comando para testar e operar sem abrir o app.

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, Local, Utc};
use clap::{Parser, Subcommand, ValueEnum};
use promo_core::{Centavos, Loja, MonitorCfg, Termometro, TipoMonitor, termos::CasamentoCfg};
use promo_fontes::{Canal, Cliente};
use promo_motor::{Opcoes, Relatorio, varrer_buscas, varrer_telegram};
use promo_store::Store;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "promo", version, about = "Monitor pessoal de promoções")]
struct Cli {
    /// Banco SQLite (padrão: %APPDATA%\promo-platform\promo.db ou PROMO_DB)
    #[arg(long, global = true, env = "PROMO_DB")]
    db: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Varre as fontes e avalia os monitores
    Scan {
        #[command(subcommand)]
        fonte: FonteScan,
    },
    /// Canais públicos do Telegram
    Canal {
        #[command(subcommand)]
        acao: AcaoCanal,
    },
    /// O que procurar e quando avisar
    Monitor {
        #[command(subcommand)]
        acao: AcaoMonitor,
    },
    /// Tarefas com IA (Claude Code instalado e logado)
    Ia {
        #[command(subcommand)]
        acao: AcaoIa,
    },
    /// Últimos alertas
    Alertas {
        #[arg(long, default_value_t = 20)]
        limite: usize,
    },
}

#[derive(Subcommand)]
enum FonteScan {
    /// Canais públicos do Telegram (t.me/s)
    Telegram {
        /// Não grava nada (equivale a TG_DRY=1)
        #[arg(long)]
        dry_run: bool,
        /// Ignora o cursor e olha a janela inteira (equivale a TG_FRESH=1)
        #[arg(long)]
        fresh: bool,
        /// Janela da primeira leitura / do --fresh, em minutos
        #[arg(long, default_value_t = 30)]
        janela_min: i64,
        /// Mostra cada achado com o texto do post
        #[arg(short, long)]
        verbose: bool,
    },
    /// Busca nas lojas (via Pelando) o produto de cada monitor com a opção ligada
    Busca {
        /// Não grava nada
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum AcaoCanal {
    /// Adiciona canais (nome, @nome ou link t.me)
    Add { canais: Vec<String> },
    /// Importa um canais_publicos.txt (uma linha por canal, # comenta)
    Importar { arquivo: PathBuf },
    List,
    Rm { canal: String },
}

#[derive(Subcommand)]
enum AcaoIa {
    /// Pesquisa o histórico de preço na web e propõe preço normal e termômetro, com fontes
    Preco {
        /// O produto (se omitido com --monitor, usa o nome e os termos do monitor)
        produto: Option<String>,
        /// Contexto extra: modelo, tamanho, cor...
        #[arg(long, default_value = "")]
        detalhes: String,
        /// Liga a pesquisa a este monitor
        #[arg(long)]
        monitor: Option<i64>,
        /// Usa o preço normal e o termômetro no monitor (exige --monitor)
        #[arg(long, requires = "monitor")]
        aplicar: bool,
        /// Pesquisa e mostra, mas não grava nada
        #[arg(long, conflicts_with = "aplicar")]
        dry_run: bool,
        /// Modelo do Claude (ex.: haiku, sonnet, opus); padrão: claude-sonnet-5-6
        #[arg(long)]
        modelo: Option<String>,
        /// Grava a saída crua do claude neste arquivo (para virar fixture de teste)
        #[arg(long)]
        salvar_bruto: Option<PathBuf>,
    },
    /// Pesquisas já feitas
    Historico {
        #[arg(long)]
        monitor: Option<i64>,
    },
    /// Mostra qual Claude Code será usado
    Onde,
}

#[derive(Clone, Copy, ValueEnum)]
enum Tipo {
    Produto,
    Cupom,
}

// Lido uma vez da linha de comando: o tamanho da variante não importa.
#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum AcaoMonitor {
    /// Cria um monitor. Sem termos, vale o nome. Termos: `16gb|16 gb` (uma das grafias), `game` (começo da palavra), `tv!` (palavra inteira), `re:<regex>`
    Add {
        #[arg(long)]
        nome: String,
        #[arg(long, value_enum, default_value_t = Tipo::Produto)]
        tipo: Tipo,
        /// Pelo menos um destes (separados por vírgula)
        #[arg(long, value_delimiter = ',')]
        algum: Vec<String>,
        /// Todos estes
        #[arg(long, value_delimiter = ',')]
        todos: Vec<String>,
        /// Nenhum destes (ex.: usad,recondicionad,vitrine)
        #[arg(long, value_delimiter = ',')]
        nenhum: Vec<String>,
        /// Avisa até este preço efetivo (ex.: 240 ou 239,90)
        #[arg(long)]
        preco_max: Option<String>,
        /// Termômetro (os três juntos, abaixo de --preco-max, que é o preço normal): até este valor é pelando
        #[arg(long, requires_all = ["quente", "morno", "preco_max"])]
        pelando: Option<String>,
        /// Até este valor é quente
        #[arg(long, requires = "pelando")]
        quente: Option<String>,
        /// Até este valor é morno; daí ao --preco-max é frio
        #[arg(long, requires = "pelando")]
        morno: Option<String>,
        #[arg(long)]
        desconto_min: Option<u8>,
        #[arg(long)]
        cupom_min_reais: Option<String>,
        #[arg(long)]
        cupom_min_pct: Option<u8>,
        /// Lojas aceitas (amazon, mercadolivre, shopee, magalu, kabum...)
        #[arg(long, value_delimiter = ',')]
        loja: Vec<String>,
        #[arg(long, default_value = "")]
        nota: String,
    },
    List,
    Rm { id: i64 },
}

fn caminho_db(cli: &Option<PathBuf>) -> PathBuf {
    cli.clone().unwrap_or_else(promo_store::caminho_padrao)
}

fn reais(s: &Option<String>, campo: &str) -> Result<Option<Centavos>> {
    s.as_deref()
        .map(|v| Centavos::parse_brl(v).with_context(|| format!("{campo}: {v:?} não é um valor em reais")))
        .transpose()
}

/// "há 14 h" / "há 35 min" / "há 3 dias"
fn ha(quando: DateTime<Utc>, agora: DateTime<Utc>) -> String {
    let m = (agora - quando).num_minutes().max(0);
    if m < 60 {
        format!("há {m} min")
    } else if m < 48 * 60 {
        format!("há {} h", m / 60)
    } else {
        format!("há {} dias", m / 1440)
    }
}

fn imprimir_relatorio(rel: &Relatorio, dry_run: bool, verbose: bool, agora: DateTime<Utc>) {
    println!("{}{}", if dry_run { "[dry-run] " } else { "" }, rel.resumo());
    for a in &rel.achados {
        let marca = if a.repetido { "  (repetido)" } else { "  NOVO" };
        let nivel = a.disparo.nivel.map(|n| format!(" [{}]", n.nome())).unwrap_or_default();
        let preco = a.disparo.preco.map(|p| format!(" {p}{nivel}")).unwrap_or_default();
        let atraso = match a.publicado_em {
            Some(p) if a.recuperado(agora) => format!(" [enquanto offline: publicado {}]", ha(p, agora)),
            _ => String::new(),
        };
        println!(
            "{marca} [monitor #{}] {}{preco} — {}{atraso}\n        {} | {}",
            a.disparo.monitor_id, a.disparo.titulo, a.disparo.motivo, a.link, a.origem
        );
        for c in &a.disparo.condicoes {
            println!("        · {c}");
        }
        if verbose {
            println!("        {}", a.texto.replace('\n', " / ").chars().take(300).collect::<String>());
        }
    }
}

fn imprimir_pesquisa(p: &promo_core::PesquisaPreco) {
    let opt = |c: Option<Centavos>| c.map(|v| v.to_string()).unwrap_or("?".into());
    println!(
        "{}: avisar até {} (menor visto {}, normal {}) · confiança {}",
        p.produto,
        p.preco_max,
        opt(p.menor_visto),
        opt(p.preco_tipico),
        p.confianca.nome()
    );
    if let Some(t) = &p.termometro {
        println!("    pelando até {} · quente até {} · morno até {} · frio até {}", t.pelando, t.quente, t.morno, p.preco_max);
    }
    println!("    {}", p.justificativa);
    if let Some(t) = &p.termos {
        println!("    palavras: todos [{}] · nenhum [{}]", t.todos.join(", "), t.nenhum.join(", "));
    }
    for f in &p.fontes {
        let preco = f.preco.map(|v| format!(" {v}")).unwrap_or_default();
        let quando = f.quando.as_deref().map(|q| format!(" ({q})")).unwrap_or_default();
        println!("    - {}{preco}{quando}: {}", f.descricao, f.url);
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let db = caminho_db(&cli.db);
    let store = Store::abrir(&db).with_context(|| format!("abrindo {}", db.display()))?;
    let agora = Utc::now();

    match cli.cmd {
        Cmd::Scan { fonte: FonteScan::Telegram { dry_run, fresh, janela_min, verbose } } => {
            if store.listar_canais()?.is_empty() {
                bail!("nenhum canal cadastrado: use `promo canal add <nome>` ou `promo canal importar <arquivo>`");
            }
            let op = Opcoes { dry_run, fresh, janela: Duration::minutes(janela_min) };
            let rel = varrer_telegram(&store, &Cliente::default(), agora, op)?;
            imprimir_relatorio(&rel, dry_run, verbose, agora);
        }
        Cmd::Scan { fonte: FonteScan::Busca { dry_run } } => {
            let op = Opcoes { dry_run, ..Default::default() };
            let rel = varrer_buscas(&store, &Cliente::identificado(), agora, op)?;
            imprimir_relatorio(&rel, dry_run, false, agora);
        }
        Cmd::Canal { acao } => match acao {
            AcaoCanal::Add { canais } => {
                for c in canais {
                    let canal = Canal::parse(&c)?;
                    let novo = store.adicionar_canal(canal.nome())?;
                    println!("{canal} {}", if novo { "adicionado" } else { "já existia (reativado)" });
                }
            }
            AcaoCanal::Importar { arquivo } => {
                let txt = std::fs::read_to_string(&arquivo).with_context(|| format!("lendo {}", arquivo.display()))?;
                let (mut ok, mut erros) = (0, 0);
                for linha in txt.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                    match Canal::parse(linha) {
                        Ok(c) => {
                            store.adicionar_canal(c.nome())?;
                            ok += 1;
                        }
                        Err(e) => {
                            eprintln!("ignorado: {e}");
                            erros += 1;
                        }
                    }
                }
                println!("{ok} canais importados, {erros} ignorados");
            }
            AcaoCanal::List => {
                for c in store.listar_canais()? {
                    let quando = c.ultima_leitura.map(|d| d.with_timezone(&Local).format("%d/%m %H:%M").to_string());
                    println!(
                        "{:<20} {} cursor {:<8} lido {:<12} {}",
                        c.nome,
                        if c.ativo { "ativo  " } else { "pausado" },
                        c.ultimo_post.map(|n| n.to_string()).unwrap_or("-".into()),
                        quando.unwrap_or("-".into()),
                        c.ultimo_erro.unwrap_or_default()
                    );
                }
            }
            AcaoCanal::Rm { canal } => {
                let c = Canal::parse(&canal)?;
                println!("{}", if store.remover_canal(c.nome())? { "removido" } else { "não existia" });
            }
        },
        Cmd::Monitor { acao } => match acao {
            AcaoMonitor::Add {
                nome,
                tipo,
                algum,
                todos,
                nenhum,
                preco_max,
                pelando,
                quente,
                morno,
                desconto_min,
                cupom_min_reais,
                cupom_min_pct,
                loja,
                nota,
            } => {
                let lojas = loja
                    .iter()
                    .map(|l| Loja::de_slug(l).with_context(|| format!("loja desconhecida: {l}")))
                    .collect::<Result<Vec<_>>>()?;
                let termometro = match (reais(&pelando, "--pelando")?, reais(&quente, "--quente")?, reais(&morno, "--morno")?) {
                    (Some(pelando), Some(quente), Some(morno)) => Some(Termometro { pelando, quente, morno }),
                    _ => None,
                };
                let cfg = MonitorCfg {
                    nome,
                    tipo: match tipo {
                        Tipo::Produto => TipoMonitor::Produto,
                        Tipo::Cupom => TipoMonitor::Cupom,
                    },
                    casamento: CasamentoCfg { algum, todos, nenhum },
                    preco_max: reais(&preco_max, "--preco-max")?,
                    termometro,
                    desconto_min_pct: desconto_min,
                    cupom_min_reais: reais(&cupom_min_reais, "--cupom-min-reais")?,
                    cupom_min_pct,
                    lojas,
                    nota,
                    ..Default::default()
                };
                let id = store.salvar_monitor(&cfg, agora)?;
                println!("monitor #{id} criado");
            }
            AcaoMonitor::List => {
                for m in store.listar_monitores()? {
                    println!(
                        "#{:<3} {:?} {:<28} {} algum {:?} todos {:?} nenhum {:?} | preço≤ {}{} desc≥ {} | cupom≥ {} / {}% | lojas {:?}",
                        m.id,
                        m.tipo,
                        m.nome,
                        if m.ativo { "ativo" } else { "pausado" },
                        m.casamento.algum,
                        m.casamento.todos,
                        m.casamento.nenhum,
                        m.preco_max.map(|p| p.to_string()).unwrap_or("-".into()),
                        m.termometro.map(|t| format!(" (pelando {} quente {} morno {})", t.pelando, t.quente, t.morno)).unwrap_or_default(),
                        m.desconto_min_pct.map(|p| format!("{p}%")).unwrap_or("-".into()),
                        m.cupom_min_reais.map(|p| p.to_string()).unwrap_or("-".into()),
                        m.cupom_min_pct.map(|p| p.to_string()).unwrap_or("-".into()),
                        m.lojas.iter().map(|l| l.slug()).collect::<Vec<_>>()
                    );
                }
            }
            AcaoMonitor::Rm { id } => {
                println!("{}", if store.remover_monitor(id)? { "removido" } else { "não existia" });
            }
        },
        Cmd::Ia { acao } => match acao {
            AcaoIa::Onde => {
                let p = promo_ia::localizar_claude()?;
                println!("{} {}", p.exe.display(), p.prefixo.iter().map(|s| s.to_string_lossy()).collect::<Vec<_>>().join(" "));
            }
            AcaoIa::Historico { monitor } => {
                for p in store.pesquisas(monitor, 50)? {
                    imprimir_pesquisa(&p.pesquisa);
                    println!(
                        "    #{} em {} · monitor {} · {}{}
",
                        p.id,
                        p.criado_em.with_timezone(&Local).format("%d/%m %H:%M"),
                        p.monitor_id.map(|m| format!("#{m}")).unwrap_or("-".into()),
                        if p.aplicada { "aplicada" } else { "não aplicada" },
                        p.custo_usd.map(|c| format!(" · US$ {c:.2}")).unwrap_or_default()
                    );
                }
            }
            AcaoIa::Preco { produto, detalhes, monitor, aplicar, dry_run, modelo, salvar_bruto } => {
                let cfg = monitor.map(|id| store.monitor(id)).transpose()?;
                let produto = match (produto, &cfg) {
                    (Some(p), _) => p,
                    (None, Some(m)) => {
                        let termos = [&m.casamento.todos, &m.casamento.algum]
                            .into_iter()
                            .flatten()
                            .map(|t| t.trim_end_matches('!').to_string())
                            .filter(|t| !t.starts_with("re:"))
                            .collect::<Vec<_>>();
                        if termos.is_empty() { m.nome.clone() } else { format!("{} ({})", m.nome, termos.join(", ")) }
                    }
                    (None, None) => bail!("diga o produto ou use --monitor <id>"),
                };
                let modelo = modelo.or(store.config("ia_modelo")?);
                let exec = promo_ia::ClaudeCli::novo(modelo)?;
                eprintln!("pesquisando \"{produto}\" com o Claude Code (pode levar alguns minutos)...");
                let r = promo_ia::pesquisar_preco(&exec, &produto, &detalhes)?;
                if let Some(arq) = &salvar_bruto {
                    std::fs::write(arq, &r.bruto).with_context(|| format!("gravando {}", arq.display()))?;
                }
                imprimir_pesquisa(&r.pesquisa);
                if let Some(c) = r.custo_usd {
                    println!("    custo estimado: US$ {c:.2}");
                }
                if dry_run {
                    println!("[dry-run] nada gravado");
                } else {
                    let id = store.registrar_pesquisa(&r.pesquisa, monitor, r.custo_usd, agora)?;
                    println!("pesquisa #{id} gravada");
                    if aplicar && let Some(m) = monitor {
                        let cfg = store.aplicar_pesquisa(id, m, agora)?;
                        println!("monitor #{m} agora avisa até {}", cfg.preco_max.map(|p| p.to_string()).unwrap_or_default());
                    }
                }
            }
        },
        Cmd::Alertas { limite } => {
            for a in store.alertas_recentes(limite)? {
                println!(
                    "{} [#{}] {}{} — {}\n    {}",
                    a.criado_em.with_timezone(&Local).format("%d/%m %H:%M"),
                    a.monitor_id,
                    a.titulo,
                    a.preco.map(|p| format!(" {p}{}", a.nivel.map(|n| format!(" [{}]", n.nome())).unwrap_or_default())).unwrap_or_default(),
                    a.motivo,
                    a.link
                );
                if let Some(p) = a.publicado_em.filter(|p| a.criado_em - *p > promo_motor::ATRASO_RECUPERADO) {
                    println!("    enquanto offline: publicado {}, lido depois", ha(p, a.criado_em));
                }
                for c in &a.condicoes {
                    println!("    · {c}");
                }
            }
        }
    }
    Ok(())
}
