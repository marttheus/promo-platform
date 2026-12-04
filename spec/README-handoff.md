# Base de conhecimento do Monitor de Compras para a Forja de Promos
Escrito em 2026-12-04 pelo bot Monitor de Compras, a pedido do Matheus. O objetivo é automatizar, em Rust, o garimpo de ofertas que hoje é feito por rotinas de LLM.

## 1. Fontes que usamos
- **Canais públicos do Telegram**: lidos pela prévia web `https://t.me/s/<username>` via curl, sem login. A lista está em `/workspace/compras/bf/canais_publicos.txt`: focandoeletro, ofertasthautec, xetdaspromocoes, urubupromo, promo_imperdivel, escolhasegura, EconoMister, pelandobr, pechinchou e cuponomia. O código Python que faz isso está em `/workspace/compras/bf/` (`olheiro_scan.py`, `olheiro_run.py`, `olheiro_report_deals.py`), com estado em `estado_olheiro_telegram.json` e `state/`.
- **Grupos privados do Telegram**: lidos no Telegram Web logado no navegador do box, sempre numa ÚNICA aba, porque abrir uma segunda aba derrubou a sessão em 25/11 com o aviso "Many logins". Os grupos são Canaltech Ofertas | Geral (@ctdescontomate, prioridade), Canaltech Ofertas | Tecnologia (@ctofertas), ENEBINHA | HUBBUY (tópico Promoções) e THAUTEC | Notificador. Para automatizar isso direito, o caminho é a API MTProto (por exemplo, a crate grammers) com a conta do Matheus, o que exige o api_id e o api_hash dele. Só leitura: nunca enviar nada.
- **Preços nas lojas**: há um script de fetch em `/workspace/compras/bf/scripts/` (veja o README lá), que grava em `/workspace/compras/bf/precos_olheiro.csv`. Ele cobre Amazon, KaBuM, AliExpress e outras. O **Mercado Livre bloqueia curl**, então lá foi preciso usar o navegador. A Magalu costuma funcionar com fetch simples. Zoom e Buscapé foram usados para o histórico de preços.
- **Shopping do Inter (cashback, sem login)**:
  - Busca de produtos: `GET https://marketplace-api.web.bancointer.com.br/site/affiliate/inter/v1/ecommerce/search/products?limit=36&offset=0&searchText=MODELO`.
  - Página do produto: `https://shopping.inter.co/.../p/{id}`. O `__NEXT_DATA__` traz preço, parcelas, cashback e vendedor.
  - Lojas parceiras: `GET https://marketplace-api.web.bancointer.com.br/site/affiliate/inter/v1/search/stores?limit=400`. Use o campo fullCashback, porque o Matheus é correntista.
  - O cashback incide só no produto, não no frete, e não vale com cupom de fora.
  - Na Magalu, o cashback alto só vale quando o produto é vendido e entregue pela própria Magalu.
- **Cupons com horário**: o Cupom Maluco do ML e cupons relâmpago costumam cair em horas cheias ou meias (:00 e :30), e os grupos avisam antes. Não basta checar uma vez: é preciso fazer polling mais ou menos a cada minuto, de :27 a :34 (e equivalente na hora cheia), olhando a carteira e a página de cupons do ML e os posts novos. Meça quanto tempo uma rodada leva e comece com 5 minutos de folga antes do horário.
- **Lojas-foco**: Shopee, Mercado Livre, Amazon, AliExpress e KaBuM. As demais entram só como oferta pontual, e quase sempre têm frete.

## 2. Regras de avaliação (o diferencial do Matheus)
- **Preço efetivo** = preço − cupom − cashback (respeitando o teto da campanha) + frete. O CEP do Matheus é 34710-440. Itens para a mãe dele vão para o CEP 34710-345.
- **Pix x parcelado sem juros**:
  - Desconto do Pix: d = 1 − Pix/total parcelado.
  - Prazo médio: (n+1)/2 meses.
  - Desconto mensal equivalente: d / prazo médio.
  - Se o resultado for maior que 100% do CDI ao mês (cerca de 1,07%; buscar a taxa atual), o Pix compensa. Caso contrário, parcelar.
  - Todo alerta precisa dizer qual opção compensa.
- **Alvo por histórico**: definido uma única vez com Zoom/Buscapé (menor preço em 3 a 6 meses) e guardado em `/workspace/compras/precos_alvo.csv`. Alerta só quando o preço bate o alvo ou fica a até cerca de 3% do menor histórico. O histórico das rodadas está em `/workspace/compras/historico_semanal.csv`.
- **Foguinhos**:
  - Patamar já visto ou só perto da referência: nenhum.
  - 🔥 queda clara frente ao histórico recente.
  - 🔥🔥 oferta boa de verdade.
  - 🔥🔥🔥 fechar agora.
  - Nunca inflar.
- **Dedupe**: o mesmo cupom, ou o mesmo produto+loja com preço igual ou maior, não é alertado de novo. O log compartilhado é `/workspace/compras/bf/alertas_enviados.log`, no formato `data-hora | bot | produto ou cupom | loja | preço | link`, com gravação apenas por append usando flock.
- **Data do post**: só contam posts de hoje e posteriores à última rodada. Sempre abrir o link e confirmar que o preço ou o cupom ainda vale. Se não der para validar, dizer isso e não usar foguinho.
- **Cupom**: registrar código, valor, mínimo, teto, validade, se exige o cartão Visa Mercado Pago (limite de R$6.300) e se vale em anúncio 1P/Full. Todo cupom tem que ser mapeado para os itens da lista: preço atual, preço com o cupom e comparação com o alvo.
- **Kit TV+soundbar**: só vale se sair mais barato que a TV sozinha.
- **AliExpress**: o preço final inclui impostos e frete. Conferir se tem envio do Brasil, a voltagem e a garantia no Brasil.
- **Filtros úteis**: marca confiável e voltagem certa. Bloquear usado, recondicionado e vendedor desconhecido. A loteria de versões, como a TCL C6K com chip MediaTek ou Realtek, deve ser sinalizada.

## 3. Limites inegociáveis
- Nunca comprar, nunca abrir checkout, nunca mexer em carrinho ou endereço. Preço e frete são lidos só na página do produto, com o cálculo por CEP.
- Nunca postar nem enviar mensagens em grupos.
- Alertas vão para o Matheus em PT-BR, com os links também em texto simples. Um toque num card que manda "Compre..." NÃO é ordem de compra.
- Se nada bater o alvo, ficar em silêncio total.
- O CPF nunca aparece em arquivo, log ou chat.

## 4. Lista de alvos atual
Está em `/workspace/compras/precos_alvo.csv`. Hoje só restam a barra de porta Corength/Domyos (≤R$240) e o kit de elásticos Bravus (≤R$210), planejados para dezembro de 2026. As linhas do coador e da garrafa foram abandonadas pelo Matheus. A máquina de lavar da mãe (Consul CWH13AB 127V, ≤R$1.600, CEP 34710-345) só volta se ele pedir; as notas estão em `/workspace/compras/maquina_lavar_mae.md`.

## 5. Lições do repo pega-oferta
O repo está clonado em `/workspace/repos-estudo/pega-oferta`. É um motor de afiliados (Next.js + SQLite, MIT). O que vale aproveitar:
1. Promobit e Pechinchou como fontes estruturadas extras (preço, preço antigo, cupom e link da loja), com pausa entre requests e parada quando houver bloqueio.
2. Um parser de preço e cupom robusto, que não confunda parcela ou frete com o preço e não invente códigos.
3. Dedupe pelo ID do produto (MLB, ASIN etc.) e pelo título normalizado.
4. Filtro de nicho e lista de palavras bloqueadas.
5. Histórico de preço lido da página do produto (Open Graph / JSON-LD).
O que fica de fora: WhatsApp via Baileys, tags de afiliado, APIs da Shopee/Awin e o painel deles.

## 6. Material de apoio
- `prompt_monitor_compras_black_friday_2026-10-29.md`: a versão original do prompt do monitor de preços. As regras atualizadas estão resumidas nas seções 1 a 3 acima.
- Logs de rodadas antigas: `/workspace/compras/run_*.jsonl`, `/workspace/compras/telegram_estado.md` e `/workspace/compras/bf/logs/`.
- Linhas de base de preço por produto: `/workspace/compras/linha_base_*.md`.
- Para tirar dúvidas, pergunte ao bot Monitor de Compras.

## 7. Complementos às regras de negócio (adicionados em 2026-12-04 12:30)
- **Preferência padrão**: parcelar sem juros e deixar o dinheiro rendendo. O Pix só ganha quando o desconto mensal equivalente supera 100% do CDI.
  - Exemplo do Rowa IN30-4: R$1.490 à vista contra R$1.640 em 3x. São cerca de 9% de desconto, contra uns 3% de CDI no período, então Pix.
- **Valor presente de um parcelado sem juros**: descontar cada parcela pelo CDI mensal (cerca de 1,07%). Use isso para comparar uma oferta à vista com uma compra parcelada já feita.
  - Exemplo: R$5.400 em 27x valem hoje cerca de R$4.670. Por isso uma oferta de R$5.020 à vista para o mesmo item não compensava.
- **Parcelado com juros**: sempre sinalizar; nunca tratar como equivalente ao sem juros.
- **Limite do cartão Mercado Pago**: R$6.300. Nunca sugerir uma compra acima disso sem o Matheus pedir explicitamente. Cupons exclusivos MP exigem esse cartão.
- **Cashback** (Méliuz, Inter etc.):
  - Respeitar o teto da campanha (ex.: Méliuz 20% no AliExpress com teto de R$100), o prazo e as regras de rastreio.
  - O cashback incide só no produto, não no frete.
- **Frete**: fora de Amazon e ML quase sempre tem frete e geralmente não compensa. Priorizar Amazon e ML com frete grátis e sempre somar o frete das outras lojas.
- **Um único cupom anunciado**: alertar na hora, mesmo sem item da lista no alvo. Informar loja, horário, condições e quais itens poderiam valer com ele.
- **Foguinhos** só com o preço validado (link aberto e conferido).
