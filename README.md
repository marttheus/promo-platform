# Promo — monitor pessoal de promoções

App de bandeja para Windows que procura o que você quer em canais **públicos** de promoções do
Telegram e nas ofertas das lojas (Amazon, Mercado Livre, Magalu, Shopee, KaBuM… via Pelando), e
mostra um pop-up com som quando aparece num preço que vale a pena. Tudo roda no seu
computador: sem conta, sem servidor, sem anúncio.

- **Monitores de produto:** basta o título ("Samsung WindFree Pro Energy 9000"): números e modelo são
  obrigatórios e, das outras palavras, pode faltar 1 a cada 3. Quem quiser controlar usa palavras-chave
  (`16gb|16 gb` grafias da mesma coisa; `game` casa "games"; `tv!` só a palavra inteira; `re:` regex),
  palavras proibidas (`usad, recondicionad`), termômetro de preço e/ou desconto mínimo, lojas aceitas.
  O preço considera o cupom do próprio post (mínimo e teto respeitados).
- **Termômetro de preço:** cada alerta diz se a oferta está **pelando**, **quente**, **morna** ou **fria**
  (preço normal). Todas as faixas avisam; acima do preço normal, silêncio, por maior que seja o desconto
  anunciado ("metade do dobro"). As faixas são por monitor: a IA preenche ou você digita.
- **Monitores de cupom:** valor mínimo em R$ ou %, por loja; cupons com horário marcado.
- **Condições dos cupons:** cada código vem com valor, mínimo, limite e categoria da própria linha
  (num "listão" cada código tem os seus), além de só no app, Prime/Meli+, primeira compra, cartão,
  horário, validade e produtos selecionados. Aparecem no alerta do monitor que bateu.
- **Cupom dentro de oferta de produto:** o código citado numa oferta ("Use o cupom X") é cruzado
  com o post do próprio cupom: se já foi **conferido**, mostra valor e condições de lá; se não,
  avisa como "não conferido". Num monitor com valor mínimo, só entra depois de aparecer em 2 ofertas
  diferentes (aí é cupom de loja ou de categoria, não de um anúncio só).
- **Recupera o que saiu com o app fechado:** ao voltar, lê cada canal para trás até o último post
  já visto, por até 12 h (depois disso os cupons já expiraram). Esses alertas vêm marcados com a
  hora em que saíram.
- **Sem repetição:** o mesmo cupom não alerta de novo por 7 dias; o mesmo produto só alerta de
  novo se o preço cair. O mesmo cupom em vários canais vira um alerta só.
- **Busca nas lojas (opcional, ligada por padrão):** a cada 30 min, procura o produto de cada monitor
  nas ofertas do [Pelando](https://www.pelando.com.br), que reúne as lojas. Grátis, sem IA, com pausa
  entre buscas e respeitando o `robots.txt`. As lojas não são consultadas direto: Zoom, Buscapé e
  Promobit proíbem robôs na busca, e Amazon/Mercado Livre/Magalu só liberam por API de parceiro.
- **Silêncio quando nada bate.** Nada é comprado, postado ou enviado em seu nome. Sem nenhum
  monitor ativo, o app não lê canal nem faz busca.
- **Pesquisa de preços e palavras-chave com IA (opcional):** com o [Claude Code](https://docs.anthropic.com/en/docs/claude-code/setup)
  instalado e uma assinatura do Claude (Pro ou Max), o app pesquisa o histórico de preço na web e
  preenche o preço normal e o termômetro, com as fontes, mais as palavras que o anúncio precisa ou não pode ter, conferidas com títulos
  de anúncios encontrados. Sem isso, tudo o mais funciona e você digita os preços.

## Instalar

1. Baixe `Promo_x.y.z_x64-setup.exe` na [página de releases](https://github.com/marttheus/promo-platform/releases/latest) e execute. Não precisa de administrador.
   O instalador não é assinado digitalmente; o Windows SmartScreen pode pedir "Mais informações →
   Executar assim mesmo".
2. O Promo abre com 10 canais de promoção já cadastrados (dá para trocar na aba **Canais**).
3. Crie seus monitores na aba **Monitores**.
4. Em **Ajustes**: iniciar com o Windows, intervalo de varredura e a conexão (opcional) com o Claude.

Fechar a janela deixa o app na bandeja; para sair, use o menu do ícone.

**Atualizações:** o app procura versão nova ao abrir e a cada 6 h. Quando há, aparece uma faixa
no topo da janela com **Atualizar agora**; nada é instalado sem esse clique. O instalador baixado
só roda se a assinatura bater com a chave pública embutida no app.

### Conectar o Claude (opcional)

1. Instale o Claude Code (link em Ajustes → "Como instalar o Claude Code").
2. Em Ajustes, clique em **Conectar ao Claude**: abre o login oficial do Claude no navegador.
   O Promo não vê nem guarda sua senha; ele só pergunta ao Claude Code se há login.
3. Clique em **Verificar de novo** e marque **Usar pesquisa com IA**.

Cada pesquisa usa o Sonnet 5.6, com o Haiku 5.5 para ler as páginas, só busca e leitura (sem acesso a
arquivos ou comandos), com teto de US$ 2 por pesquisa na estimativa do Claude Code (que pode vir acima do real). A resposta só é aceita com fontes com link e
valores coerentes, e "pelando" nunca fica abaixo do menor preço já visto; os preços só vão para o monitor quando você clica em usar.

## Privacidade

Os dados ficam em `%APPDATA%\promo-platform\promo.db` (SQLite). O app acessa apenas
`t.me/s/<canal>` dos canais cadastrados, a busca do Pelando (se ligada) e, se você ativar, o Claude
Code da sua máquina, além de `github.com` para procurar atualizações.

## Para desenvolvedores

Rust (edition 2024) + Tauri 2. Workspace:

| crate | o que faz |
|---|---|
| `promo-core` | domínio puro: dinheiro em centavos, preços, cupons, lojas, monitores |
| `promo-fontes` | prévia pública dos canais (`t.me/s`) e busca do Pelando |
| `promo-store` | SQLite: monitores, canais com cursor, alertas com dedupe, pesquisas |
| `promo-motor` | uma rodada: lê, avalia, grava só o que é novo |
| `promo-ia` | `claude -p` com JSON Schema e validação da resposta |
| `promo-cli` | `promo scan telegram --dry-run`, `promo monitor add`, `promo ia preco`… |
| `app/src-tauri` | app de bandeja (vigia, pop-up com som, janela) |

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p promo-cli -- scan telegram --dry-run --fresh
cd app; npm install; npx tauri build      # gera o instalador em target\release\bundle\nsis
```

`PROMO_DB` troca o banco (útil para testar sem mexer no seu); `PROMO_CLAUDE` aponta para outro
executável do Claude Code.

### Versões e releases

Todo push na `main` vira uma release (`.github/workflows/release.yml`): o workflow calcula a
versão, roda os testes, gera o instalador, assina com a chave do updater e publica a release com
a tag `vX.Y.Z` e o `latest.json` que os apps instalados consultam. As notas são os títulos dos
commits desde a release anterior. Pushes que só mexem em `.md`/`LICENSE` não geram release; PRs só
rodam testes e clippy (`ci.yml`).

A versão é a da última tag com o patch +1 (`v0.2.4` → `0.2.5`). Para subir minor ou major, troque
`version` em `[workspace.package]` do `Cargo.toml` (ex.: `0.3.0`) no mesmo push: se for maior que a
última tag, é ela que vale.

A chave privada fica fora do repositório (`%USERPROFILE%\.tauri\promo-updater.key`) e no secret
`TAURI_SIGNING_PRIVATE_KEY` do GitHub. **Se ela se perder, os apps instalados não aceitam mais
atualizações** (seria preciso reinstalar à mão uma versão com chave nova): guarde uma cópia.

Licença MIT.
