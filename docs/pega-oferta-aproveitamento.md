# pega-oferta: o que aproveitar para alerta pessoal — 2026-12-04

Fonte: https://github.com/matheusmongarde/pega-oferta (commit `6ba0367`, 03/12), idêntico à
cópia em `spec/pega-oferta`. Licença MIT.

O pega-oferta é um **motor de afiliado**: coleta ofertas, troca o link pelo de afiliado e dispara
em grupos (WhatsApp/Telegram). O nosso caso é o contrário: **poucas coisas que eu quero, muitas
fontes, um alerta só quando bate a regra**. Então o que interessa é a parte de *coleta e leitura*,
não a de *publicação*.

## Trazer

### 1. Leitura de canal público do Telegram (`telegram-publico.ts`, `coletor.ts`)
- `canalTelegramDaUrl`: aceita `@canal`, `canal`, `t.me/canal`, `t.me/s/canal`; recusa
  `t.me/+convite` e `joinchat` (privado não tem prévia). Bom para a tela "adicionar canal".
- `htmlParaTexto`: mantém o endereço real de cada link ao lado do texto visível.
- Ignora post de outro canal no meio da página e a citação de resposta.
- **Cursor sem corte de idade**: com cursor, pega tudo com `id > ultimo_post`; só na primeira
  leitura usa janela de 30 min. Corrige o bug do Python, que perde posts quando fica parado
  mais de 90 min.
- Cursor gravado com `MAX(ultimo_post, novo)` (nunca volta atrás).
- No máximo uma leitura por canal por minuto.

### 2. Parser de preço (`preco.ts`)
- Remove antes de procurar preço: parcela (`10x de R$`), frete (até 4 palavras entre "frete" e
  o valor, mas não "frete grátis por R$ 99"), `acima de`, `compras a partir de`, `mínimo`,
  `cashback de`, `economize`.
- "De R$ X por R$ Y" tem prioridade e dá o preço antigo e o % de desconto.
- Vários valores sem de/por: menor = atual, maior = antigo, só se o desconto for plausível (≤ 90%).

### 3. Cupom (`parser.ts`)
- `pareceCodigoCupom`: 4–22 caracteres, só `[A-Za-z0-9_-]`, maiúsculo ou com número, fora de uma
  lista de palavras que nunca são código (ABAIXO, AQUI, SITE, APP, FRETE…).
- Tira as URLs do texto antes de procurar código.

### 4. Link até a loja (`afiliado.ts`)
- `extrairUrls`: pega também link sem `https://` (`amzn.to/x`, `meli.la/x`) e descarta convite
  de grupo e rede social.
- `desencurtarUrl`: segue até 10 redirecionamentos (cutt.ly, onelink, meli.la, vitrine do ML)
  até chegar numa página de produto; `chegouNaLoja` recusa página de captcha/login/erro.
  Isso é o que permite **abrir o link e confirmar o preço** antes de alertar (regra do README).
- `extrairHashDedup`: id do produto por loja — ASIN (Amazon), MLB (ML), item Shopee, item
  AliExpress; senão URL sem query.

### 5. Dedupe (`coletor.ts`)
- Três níveis: mesmo id de produto; mesma URL final; mesmo título normalizado (sem acento,
  minúsculo, só `[a-z0-9 ]`, ≥ 12 caracteres) dentro de 24 h.
- Reserva em memória enquanto a oferta está sendo processada (duas fontes ao mesmo tempo não
  geram dois alertas).

### 6. Monitor por URL (`api/monitor`, `automacao.ts`, `scraper-og.ts`)
É exatamente a entrada mais simples para o nosso app: **colo o link do produto + preço-alvo**.
- Lê título, foto e preço da página: `og:title`, `og:image`, `product:price:amount`,
  `itemprop=price`, JSON-LD `price`/`lowPrice`, e preço antigo em `highPrice`/`listPrice`.
- Guarda preço atual, menor preço visto e status `alvo_atingido`/`monitorando`.
- Cada leitura entra num histórico de preço por produto (base para o gráfico).

### 7. Promobit e Pechinchou (`coletor.ts`)
- Os dois são Next.js: a lista vem pronta no `<script id="__NEXT_DATA__">`.
  - Promobit: `props.pageProps.serverOffers.offers[]` (`offerId`, `offerTitle`, `offerPrice`,
    `offerOldPrice`, `offerCoupon`, `storeDomain`) e cupons em `serverCoupons`/`coupons`.
  - Pechinchou: `props.pageProps.promos.results[]` (`title`, `price`, `old_price`, `long_url`,
    `coupons`, `status == "ACTIVE"`).
- Promobit esconde o link da loja atrás de `/Redirect/to/{id}/`: **uma consulta por vez, 1,2 s
  entre elas, 15 min de descanso em 403/429**. No nosso caso só resolvemos o link das ofertas que
  já casaram com algum monitor, então são poucas requisições.
- Páginas por categoria do Promobit (`/promocoes/<categoria>/`) servem de fonte por assunto.

### 8. Termos de busca amigáveis (`nichos.ts`)
- Sintaxe sem regex: `tv!` casa só a palavra inteira; `game` casa o começo (`gamer`, `games`).
  Texto normalizado (sem acento, minúsculo). Boa para o campo "palavras" do monitor; regex fica
  como opção avançada.

### 9. Filtros por monitor (`passaNosFiltros`)
- Palavras bloqueadas (usado, recondicionado, vitrine…) e preço mínimo/máximo.

### 10. Rede segura (`rede-segura.ts`)
- Só abre endereço público e checa cada redirecionamento (bloqueia 127.x, 192.168.x, 10.x,
  169.254.x, IPv6 local). Importante porque o app abre links de posts de estranhos **no meu
  computador**: um link malicioso não pode fazer o app acessar o roteador ou a rede de casa.

## Testes comparativos (mesmos textos que quebraram o Python)

| Texto | Python `tg_scan` | pega-oferta | Certo |
|---|---|---|---|
| `R$ 50 OFF acima de R$ 199` | 50, 199 (199 vira preço) | **50** | sem preço |
| `por 10x de R$ 25,00` | 10 | sem preço | sem preço (é parcela) |
| `De R$ 299,99 por R$ 239,90` | 299,99 e 239,90 | 239,90 (antigo 299,99, −20%) | ✔ pega-oferta |
| `R$ 239,90 + frete R$ 19,90` | 239,90 e 19,90 | 239,90 | ✔ pega-oferta |
| `R$ 279 com R$ 40 de cashback` | 279 e 40 | **40, antigo 279, −86%** | 279 |
| Geladeira LG (De/Por + 12x) | — | 6.736 (antigo 8.420) | ✔ pega-oferta |

| Texto | Python | pega-oferta | Certo |
|---|---|---|---|
| `CUPOM MAGALU APP … Use o Cupom: CUPOMAPPNATALINO` | MAGALU, CUPOMAPPNATALINO | MAGALU | CUPOMAPPNATALINO |
| `SAIUU CUPOM MERCADO LIVRE! VFMELI` | MERCADO | MERCADO | VFMELI |
| `… 60W AVTE01 … Cupom aqui` | AVTE01 | AVTE01 | nenhum |
| `Cupom KaBuM! / 10% OFF Site Todo: / SOTEMNOKABUM` | SOTEMNOKABUM | **nada** | SOTEMNOKABUM |
| `R$350 OFF em R$3000 - / INFLU350BLACK` | INFLU350BLACK | **nada** | INFLU350BLACK |

Os testes do próprio pega-oferta passam (28/28), mas não cobrem esses casos.

Conclusão: o parser de preço do pega-oferta é a melhor base, faltando excluir `R$ X OFF` e
`R$ X de cashback/desconto`. Para cupom nenhum dos dois serve sozinho: juntar a validação do
pega-oferta com a busca por código sozinho na linha do Python, aumentar a lista de palavras
proibidas (nomes de loja: MAGALU, MERCADO, KABUM, SHOPEE…), devolver todos os códigos e não só
o primeiro, e mandar os casos que sobrarem ambíguos para a IA. Todos os textos das duas tabelas
viram testes do nosso parser.

## Deixar de fora
Afiliado (`afiliado.ts` na parte de tags, `shopee-api.ts`, Awin), disparo em grupos
(`disparador.ts`, `grupos.ts`, `buffer.ts`, WhatsApp/Baileys), arte de cupom, CRM, link próprio
e rastreio de cliques, login/tokens do painel, a nota 0–100 (feita para escolher o que postar,
não para decidir se *eu* compro).
