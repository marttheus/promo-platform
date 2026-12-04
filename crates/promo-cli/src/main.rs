//! `promo`: linha de comando para testar e operar sem abrir o app.

use anyhow::{Context, Result, bail};
use chrono::{Duration, Local, Utc};
use clap::{Parser, Subcommand, ValueEnum};
use promo_core::{Centavos, Loja, MonitorCfg, TipoMonitor, termos::CasamentoCfg};
use promo_fontes::{Canal, Cliente};
use promo_motor::{Opcoes, varrer_telegram};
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

#[derive(Clone, Copy, ValueEnum)]
enum Tipo {
    Produto,
    Cupom,
}

#[derive(Subcommand)]
enum AcaoMonitor {
    /// Cria um monitor. Termos: `game` (começo da palavra), `tv!` (palavra inteira), `re:<regex>`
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
    cli.clone().unwrap_or_else(|| {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        base.join("promo-platform").join("promo.db")
    })
}

fn reais(s: &Option<String>, campo: &str) -> Result<Option<Centavos>> {
    s.as_deref()
        .map(|v| Centavos::parse_brl(v).with_context(|| format!("{campo}: {v:?} não é um valor em reais")))
        .transpose()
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
            println!("{}{}", if dry_run { "[dry-run] " } else { "" }, rel.resumo());
            for a in &rel.achados {
                let marca = if a.repetido { "  (repetido)" } else { "  NOVO" };
                let preco = a.disparo.preco.map(|p| format!(" {p}")).unwrap_or_default();
                println!(
                    "{marca} [monitor #{}] {}{preco} — {}\n        {} | {}",
                    a.disparo.monitor_id, a.disparo.titulo, a.disparo.motivo, a.link, a.origem
                );
                if verbose {
                    println!("        {}", a.texto.replace('\n', " / ").chars().take(300).collect::<String>());
                }
            }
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
                let cfg = MonitorCfg {
                    nome,
                    tipo: match tipo {
                        Tipo::Produto => TipoMonitor::Produto,
                        Tipo::Cupom => TipoMonitor::Cupom,
                    },
                    casamento: CasamentoCfg { algum, todos, nenhum },
                    preco_max: reais(&preco_max, "--preco-max")?,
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
                        "#{:<3} {:?} {:<28} {} algum {:?} todos {:?} nenhum {:?} | preço≤ {} desc≥ {} | cupom≥ {} / {}% | lojas {:?}",
                        m.id,
                        m.tipo,
                        m.nome,
                        if m.ativo { "ativo" } else { "pausado" },
                        m.casamento.algum,
                        m.casamento.todos,
                        m.casamento.nenhum,
                        m.preco_max.map(|p| p.to_string()).unwrap_or("-".into()),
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
        Cmd::Alertas { limite } => {
            for a in store.alertas_recentes(limite)? {
                println!(
                    "{} [#{}] {}{} — {}\n    {}",
                    a.criado_em.with_timezone(&Local).format("%d/%m %H:%M"),
                    a.monitor_id,
                    a.titulo,
                    a.preco.map(|p| format!(" {p}")).unwrap_or_default(),
                    a.motivo,
                    a.link
                );
            }
        }
    }
    Ok(())
}
