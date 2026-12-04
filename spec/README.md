# BF scripts (26-28/11/2026) - HTTP puro, nunca browser/Telegram Web
- tg_scan.py   : 10 canais de canais_publicos.txt via t.me/s, a cada 2 min -> candidatos/telegram.jsonl
- price_scan.py: fontes do precos_alvo.csv (+Buscape espelho do Zoom, +AchaPromo da observacao, +urls_extra) a cada 10 min
                 -> precos_olheiro.csv (leituras) e candidatos/precos.jsonl
- produtos.json: aliases/regex por modelo (editavel). Teto = max(alvo, menor*1.03, avisar_ate_extra), cap 'teto'.
- runner.sh ensure|status|stop : loop setsid+pidfile+flock (sem cron no box), para sozinho 28/11 23:59.
- novos.sh telegram|precos : imprime candidatos nao consumidos e avanca cursor; vazio = nada impresso.
Comando de rotina: bash /workspace/compras/bf/scripts/runner.sh ensure; bash /workspace/compras/bf/scripts/novos.sh telegram
Logs: bf/logs/*.log ; estado: bf/state/ ; teste sem gravar: TG_DRY=1 [TG_FRESH=1] python3 tg_scan.py -v
