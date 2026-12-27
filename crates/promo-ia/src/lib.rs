//! A parte não determinística: pesquisa de preço com o Claude Code instalado na
//! máquina (`claude -p`, login da assinatura). A resposta passa pelo `--json-schema`
//! e depois pela validação de `promo_core::pesquisa`; nada da IA é gravado sem isso.

use promo_core::pesquisa::{ErroPesquisa, PesquisaBruta, PesquisaPreco};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Pesquisa com busca na web leva alguns minutos; passou disso, desiste.
pub const TEMPO_MAXIMO: Duration = Duration::from_secs(10 * 60);
/// Pesquisa web com resposta estruturada não precisa do modelo mais caro.
/// Versão fixa: o apelido "sonnet" depende da versão do Claude Code instalada e pode dar num
/// modelo antigo.
pub const MODELO_PADRAO: &str = "claude-sonnet-5-6";
/// Quem lê as páginas e resultados de busca (o grosso do texto). O Claude Code decide quando
/// acionar; aqui só se fixa a versão, porque a padrão dele (4.5) custa 10x mais por token.
pub const MODELO_LEITURA: &str = "claude-haiku-5-5";
/// Teto por pesquisa, na conta do Claude Code. Versões que não conhecem os modelos 5.x (ex.: 2.1.86)
/// usam o preço do Sonnet 4.6 para todos: uma pesquisa de ~US$ 0,20 aparece como US$ 0,82.
pub const TETO_USD: &str = "2.00";

#[derive(Debug, thiserror::Error)]
pub enum ErroIa {
    #[error("Claude Code não encontrado: instale (npm i -g @anthropic-ai/claude-code) ou defina PROMO_CLAUDE")]
    NaoEncontrado,
    #[error("o Claude Code não está logado (ou o login expirou): abra um terminal, rode `claude` e use /login")]
    NaoLogado,
    #[error("não consegui rodar o Claude Code: {0}")]
    Execucao(String),
    #[error("a pesquisa passou de {} minutos e foi interrompida", TEMPO_MAXIMO.as_secs() / 60)]
    Tempo,
    #[error("o Claude Code devolveu erro: {0}")]
    Claude(String),
    #[error("resposta fora do formato pedido: {0}")]
    Formato(String),
    #[error("{0}")]
    Pesquisa(#[from] ErroPesquisa),
}

/// Como chamar o Claude Code nesta máquina.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Programa {
    pub exe: PathBuf,
    /// Argumentos antes dos do `claude` (ex.: o `cli.js` quando roda via node).
    pub prefixo: Vec<OsString>,
}

fn no_path(nome: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(nome)).find(|p| p.is_file())
}

/// Instalação via npm no Windows: `claude.cmd` ao lado de `node_modules/@anthropic-ai/claude-code/cli.js`.
/// Rodamos o `cli.js` com node direto: passar JSON por `.cmd` exige escapar para o cmd.exe.
fn via_npm(dir: &Path) -> Option<Programa> {
    let cli = dir.join("node_modules").join("@anthropic-ai").join("claude-code").join("cli.js");
    if !cli.is_file() {
        return None;
    }
    let node_local = dir.join("node.exe");
    let exe = if node_local.is_file() { node_local } else { no_path("node.exe").or_else(|| no_path("node"))? };
    Some(Programa { exe, prefixo: vec![cli.into_os_string()] })
}

pub fn localizar_claude() -> Result<Programa, ErroIa> {
    if let Some(p) = std::env::var_os("PROMO_CLAUDE").map(PathBuf::from) {
        if !p.is_file() {
            return Err(ErroIa::NaoEncontrado);
        }
        if p.extension().is_some_and(|e| e == "js") {
            let node = no_path("node.exe").or_else(|| no_path("node")).ok_or(ErroIa::NaoEncontrado)?;
            return Ok(Programa { exe: node, prefixo: vec![p.into_os_string()] });
        }
        return Ok(Programa { exe: p, prefixo: vec![] });
    }
    if let Some(exe) = no_path("claude.exe") {
        return Ok(Programa { exe, prefixo: vec![] });
    }
    if let Some(p) = no_path("claude.cmd").and_then(|c| via_npm(c.parent()?)) {
        return Ok(p);
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    for c in home.iter().flat_map(|h| [h.join(".local/bin/claude.exe"), h.join(".claude/local/claude.exe")]) {
        if c.is_file() {
            return Ok(Programa { exe: c, prefixo: vec![] });
        }
    }
    if let Some(exe) = no_path("claude") {
        return Ok(Programa { exe, prefixo: vec![] });
    }
    Err(ErroIa::NaoEncontrado)
}

/// Quem roda o prompt. A implementação real é [`ClaudeCli`]; os testes usam saídas gravadas.
pub trait Executor {
    /// Devolve o stdout do `claude -p --output-format json`.
    fn executar(&self, prompt: &str, schema: &str) -> Result<String, ErroIa>;
}

pub struct ClaudeCli {
    pub programa: Programa,
    /// `None` usa [`MODELO_PADRAO`].
    pub modelo: Option<String>,
}

impl ClaudeCli {
    pub fn novo(modelo: Option<String>) -> Result<Self, ErroIa> {
        Ok(ClaudeCli { programa: localizar_claude()?, modelo })
    }

    fn argumentos(&self, schema: &str) -> Vec<OsString> {
        let mut a: Vec<OsString> = self.programa.prefixo.clone();
        for s in [
            "-p",
            "--output-format",
            "json",
            "--json-schema",
            schema,
            // Só busca e leitura de páginas: nada de shell, arquivos ou MCP.
            "--tools",
            "WebSearch,WebFetch",
            "--allowedTools",
            "WebSearch,WebFetch",
            "--permission-mode",
            "dontAsk",
            "--strict-mcp-config",
            "--no-session-persistence",
            "--max-budget-usd",
            TETO_USD,
        ] {
            a.push(s.into());
        }
        a.push("--model".into());
        a.push(self.modelo.as_deref().unwrap_or(MODELO_PADRAO).into());
        a
    }
}

impl Executor for ClaudeCli {
    fn executar(&self, prompt: &str, schema: &str) -> Result<String, ErroIa> {
        let (out, err) = rodar(&self.programa.exe, self.argumentos(schema), Some(prompt), TEMPO_MAXIMO)?;
        if out.trim().is_empty() {
            return Err(ErroIa::Execucao(err.chars().take(500).collect()));
        }
        Ok(out)
    }
}

/// Roda o programa sem janela, numa pasta neutra (sem CLAUDE.md de projeto nenhum),
/// com entrada opcional pelo stdin e tempo máximo. Devolve (stdout, stderr).
fn rodar(exe: &Path, args: Vec<OsString>, entrada: Option<&str>, tempo: Duration) -> Result<(String, String), ErroIa> {
    let pasta = std::env::temp_dir().join("promo-platform-ia");
    let _ = std::fs::create_dir_all(&pasta);
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(&pasta)
        .env("ANTHROPIC_DEFAULT_HAIKU_MODEL", MODELO_LEITURA)
        .stdin(if entrada.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut filho = cmd.spawn().map_err(|e| ErroIa::Execucao(e.to_string()))?;
    if let Some(texto) = entrada {
        // O prompt vai pelo stdin: nada de aspas para escapar na linha de comando.
        let mut stdin = filho.stdin.take().expect("stdin configurado");
        stdin.write_all(texto.as_bytes()).map_err(|e| ErroIa::Execucao(e.to_string()))?;
    }
    let mut saida = filho.stdout.take().expect("stdout configurado");
    let mut erro = filho.stderr.take().expect("stderr configurado");
    let leitor = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = saida.read_to_string(&mut s);
        s
    });
    let leitor_erro = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = erro.read_to_string(&mut s);
        s
    });
    let limite = Instant::now() + tempo;
    loop {
        match filho.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() > limite => {
                let _ = filho.kill();
                let _ = filho.wait();
                return Err(ErroIa::Tempo);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(ErroIa::Execucao(e.to_string())),
        }
    }
    Ok((leitor.join().unwrap_or_default(), leitor_erro.join().unwrap_or_default()))
}

// ---------- conexão (login da assinatura) ----------

/// Situação do Claude Code nesta máquina, para a tela de Ajustes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct StatusClaude {
    pub instalado: bool,
    pub logado: bool,
    /// "claude.ai" (assinatura) ou "console" (API, cobrada à parte).
    pub metodo: Option<String>,
    /// Plano da assinatura (pro, max...).
    pub plano: Option<String>,
    pub conta: Option<String>,
    pub erro: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthStatus {
    #[serde(default)]
    logged_in: bool,
    auth_method: Option<String>,
    subscription_type: Option<String>,
    email: Option<String>,
}

/// Lê a saída de `claude auth status --json`.
pub fn ler_status(json: &str) -> StatusClaude {
    match serde_json::from_str::<AuthStatus>(json.trim()) {
        Ok(a) => StatusClaude {
            instalado: true,
            logado: a.logged_in,
            metodo: a.auth_method.filter(|_| a.logged_in),
            plano: a.subscription_type.filter(|_| a.logged_in),
            conta: a.email.filter(|_| a.logged_in),
            erro: None,
        },
        Err(_) => StatusClaude {
            instalado: true,
            erro: Some(format!("resposta inesperada de `claude auth status`: {}", json.chars().take(200).collect::<String>())),
            ..Default::default()
        },
    }
}

/// Pergunta ao Claude Code se há login. Não gasta uso da assinatura.
pub fn status_claude() -> StatusClaude {
    let Ok(p) = localizar_claude() else { return StatusClaude::default() };
    let mut args = p.prefixo.clone();
    args.extend(["auth", "status", "--json"].map(OsString::from));
    match rodar(&p.exe, args, None, Duration::from_secs(30)) {
        Ok((out, _)) => ler_status(&out),
        Err(e) => StatusClaude { instalado: true, erro: Some(e.to_string()), ..Default::default() },
    }
}

/// Abre uma janela de console com `claude auth login --claudeai`: o login (navegador) é
/// do usuário; o app só verifica o resultado depois com [`status_claude`].
pub fn abrir_login() -> Result<(), ErroIa> {
    let p = localizar_claude()?;
    let mut cmd = Command::new(&p.exe);
    cmd.args(&p.prefixo).args(["auth", "login", "--claudeai"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        cmd.creation_flags(CREATE_NEW_CONSOLE);
    }
    cmd.spawn().map(|_| ()).map_err(|e| ErroIa::Execucao(e.to_string()))
}

// ---------- resposta ----------

#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    subtype: String,
    #[serde(default)]
    result: Option<String>,
    #[serde(default)]
    structured_output: Option<serde_json::Value>,
    #[serde(default)]
    total_cost_usd: Option<f64>,
}

/// Lê o envelope do `--output-format json` e devolve o objeto estruturado e o custo.
pub fn ler_envelope(stdout: &str) -> Result<(serde_json::Value, Option<f64>), ErroIa> {
    // Alguma versão pode imprimir avisos antes; o envelope é a última linha que começa com '{'.
    let linha = stdout.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or(stdout);
    let env: Envelope = serde_json::from_str(linha.trim())
        .map_err(|e| ErroIa::Formato(format!("envelope do claude ilegível ({e})")))?;
    let texto = env.result.clone().unwrap_or_default();
    if env.is_error || env.subtype.starts_with("error") {
        let t = texto.to_lowercase();
        if t.contains("authenticat") || t.contains("/login") || t.contains("oauth") || t.contains("not logged in") {
            return Err(ErroIa::NaoLogado);
        }
        let msg = if texto.is_empty() { env.subtype } else { texto };
        return Err(ErroIa::Claude(msg.chars().take(500).collect()));
    }
    if let Some(v) = env.structured_output.filter(|v| v.is_object()) {
        return Ok((v, env.total_cost_usd));
    }
    // Sem o campo estruturado: aceita o JSON no texto (com ou sem cerca ```json).
    let (ini, fim) = (texto.find('{'), texto.rfind('}'));
    match (ini, fim) {
        (Some(i), Some(f)) if f > i => serde_json::from_str(&texto[i..=f])
            .map(|v| (v, env.total_cost_usd))
            .map_err(|e| ErroIa::Formato(e.to_string())),
        _ => Err(ErroIa::Formato("a resposta não trouxe JSON".into())),
    }
}

// ---------- pesquisa de preço ----------

pub const SCHEMA_PESQUISA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["produto", "menor_preco_visto", "preco_tipico", "termometro", "confianca", "justificativa", "fontes", "palavras_obrigatorias", "palavras_proibidas", "titulos_exemplo"],
  "properties": {
    "produto": {"type": "string", "description": "Nome do produto como identificado"},
    "menor_preco_visto": {"type": ["number", "null"], "description": "Menor preço à vista encontrado nos últimos ~6 meses, em reais"},
    "preco_tipico": {"type": "number", "description": "Preço normal: o que se paga de verdade fora de promoção, em reais"},
    "termometro": {
      "type": "object",
      "additionalProperties": false,
      "required": ["pelando", "quente", "morno"],
      "description": "Até que preço em reais (ex.: 239.90) vale cada nível: pelando < quente < morno < preco_tipico",
      "properties": {
        "pelando": {"type": "number"},
        "quente": {"type": "number"},
        "morno": {"type": "number"}
      }
    },
    "confianca": {"type": "string", "enum": ["baixa", "media", "alta"]},
    "justificativa": {"type": "string", "description": "2 a 5 frases, em português"},
    "fontes": {
      "type": "array",
      "minItems": 1,
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["url", "descricao", "preco", "quando"],
        "properties": {
          "url": {"type": "string"},
          "descricao": {"type": "string"},
          "preco": {"type": ["number", "null"]},
          "quando": {"type": ["string", "null"]}
        }
      }
    },
    "palavras_obrigatorias": {
      "type": "array",
      "minItems": 1,
      "description": "Uma lista por característica que todo anúncio do produto traz; dentro dela, as grafias",
      "items": {"type": "array", "minItems": 1, "items": {"type": "string"}}
    },
    "palavras_proibidas": {"type": "array", "items": {"type": "string"}},
    "titulos_exemplo": {"type": "array", "items": {"type": "string"}, "description": "Títulos de anúncios reais deste produto, copiados das páginas"}
  }
}"#;

pub fn prompt_pesquisa(produto: &str, detalhes: &str) -> String {
    let detalhes = if detalhes.trim().is_empty() { String::new() } else { format!("\nDetalhes: {}", detalhes.trim()) };
    format!(
        "Você ajuda a montar o termômetro de preço de um alerta pessoal de promoção no Brasil.

Produto: {produto}{detalhes}

Pesquise na web o histórico de preço deste produto (novo, vendido no Brasil, em reais), \
por exemplo em comparadores e históricos (Zoom, Buscapé, Google Shopping), em sites de \
promoções (Promobit, Pelando, Pechinchou) e nas lojas. Considere o preço à vista/Pix.

Regras:
- Não invente números: todo preço que você usar (inclusive o menor_preco_visto) precisa estar em `fontes`, com o link da página onde aparece e o valor no campo `preco`.
- Em `fontes` só entra o mesmo produto: outro tamanho, modelo ou kit fica de fora.
- Se uma página bloquear o acesso, não tente contornar; use outra fonte.
- Ignore usados, recondicionados, importados sem garantia e variações diferentes do produto.
- preco_tipico: o preço normal, quanto se paga de verdade hoje num dia sem promoção. Não use o preço \
riscado (\"De R$ ...\") nem o preço de tabela: lojas inflam esse valor para o desconto parecer maior.
- termometro: o maior preço que ainda conta em cada nível. Os três sobem e ficam abaixo do preco_tipico \
(entre morno e preco_tipico o alerta sai como \"frio\", preço normal):
  - pelando: oferta rara, das melhores dos últimos ~6 meses. Igual ou pouco acima do menor_preco_visto, nunca \
abaixo dele, e sem se basear num erro de preço isolado.
  - quente: promoção boa, que aparece de vez em quando (datas de oferta, cupom).
  - morno: só um pouco mais barato que o normal, mas economia de verdade.
  Baseie-se nos preços que você encontrou; se o preço quase não varia, as faixas ficam próximas.
- confianca: \"alta\" com várias fontes concordando; \"baixa\" se achou pouca coisa.
- Valores em reais como número (239.90), sem \"R$\".

Sugira também as palavras que o alerta usa para reconhecer o produto no título dos anúncios:
- titulos_exemplo: de 3 a 10 títulos de anúncios reais deste produto, copiados das páginas que você viu, de lojas diferentes. Não invente.
- palavras_obrigatorias: o mínimo que separa este produto dos outros (em geral 2 a 4 itens: marca, linha ou modelo, \
capacidade ou tamanho). O anúncio precisa ter TODOS os itens, então deixe de fora o que alguns anúncios omitem. \
Cada item é uma lista de grafias da mesma coisa, ex.: [[\"samsung\"], [\"windfree\", \"wind free\"], [\"9000\", \"9.000\"]].
- Nunca deixe só a marca ou só a capacidade: casaria com celular, TV e outros produtos. Se o produto é uma categoria \
(ex.: memória RAM 16GB), use a categoria e a característica.
- palavras_proibidas: o que aparece em anúncios parecidos que não interessam (ex.: usad, recondicionad, peças, \
acessórios, outros produtos que citam as mesmas palavras). Cada uma casa pelo começo da palavra.

Responda só com o JSON pedido."
    )
}

#[derive(Debug, Clone)]
pub struct Resultado {
    pub pesquisa: PesquisaPreco,
    pub custo_usd: Option<f64>,
    /// Saída crua do `claude -p`, para guardar como fixture.
    pub bruto: String,
}

pub fn pesquisar_preco(exec: &dyn Executor, produto: &str, detalhes: &str) -> Result<Resultado, ErroIa> {
    let produto = produto.trim();
    if produto.is_empty() || produto.chars().count() > 200 {
        return Err(ErroIa::Formato("diga o produto em até 200 caracteres".into()));
    }
    let detalhes: String = detalhes.chars().take(500).collect();
    let saida = exec.executar(&prompt_pesquisa(produto, &detalhes), SCHEMA_PESQUISA)?;
    let (valor, custo_usd) = ler_envelope(&saida)?;
    let bruta: PesquisaBruta = serde_json::from_value(valor).map_err(|e| ErroIa::Formato(e.to_string()))?;
    Ok(Resultado { pesquisa: bruta.validar()?, custo_usd, bruto: saida })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn schema_e_json_valido() {
        let v: serde_json::Value = serde_json::from_str(SCHEMA_PESQUISA).unwrap();
        assert_eq!(v["required"].as_array().unwrap().len(), 10);
    }

    #[test]
    fn argumentos_restringem_ferramentas() {
        let c = ClaudeCli {
            programa: Programa { exe: "node".into(), prefixo: vec!["cli.js".into()] },
            modelo: Some("sonnet".into()),
        };
        let a: Vec<String> = c.argumentos("{}").into_iter().map(|s| s.into_string().unwrap()).collect();
        assert_eq!(a[0], "cli.js");
        let i = a.iter().position(|s| s == "--tools").unwrap();
        assert_eq!(a[i + 1], "WebSearch,WebFetch");
        assert!(a.contains(&"--strict-mcp-config".to_string()));
        assert!(!a.iter().any(|s| s.contains("bypass")));
        assert_eq!(a[a.len() - 2..], ["--model", "sonnet"]);
        let padrao = ClaudeCli { modelo: None, ..c }.argumentos("{}");
        assert_eq!(padrao.last().unwrap(), "claude-sonnet-5-6");
    }

    #[test]
    fn le_status_de_login() {
        let s = ler_status(r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty",
            "email":"pessoa@exemplo.com","orgId":"x","orgName":"y","subscriptionType":"pro"}"#);
        assert!(s.instalado && s.logado);
        assert_eq!(s.metodo.as_deref(), Some("claude.ai"));
        assert_eq!(s.plano.as_deref(), Some("pro"));
        let fora = ler_status(r#"{"loggedIn":false,"authMethod":"none"}"#);
        assert!(fora.instalado && !fora.logado && fora.metodo.is_none());
        assert!(ler_status("Error: algo").erro.is_some());
    }

    #[test]
    fn prompt_inclui_produto_e_detalhes() {
        let p = prompt_pesquisa("Barra Domyos", "  modelo 2024 ");
        assert!(p.contains("Produto: Barra Domyos\nDetalhes: modelo 2024"));
        assert!(!prompt_pesquisa("X", " ").contains("Detalhes"));
    }
}
