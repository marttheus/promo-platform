#!/usr/bin/env python3
import json
import pathlib

ex_path = pathlib.Path("/tmp/olheiro_run_latest.exit")
ex = int(ex_path.read_text().strip() or "1") if ex_path.exists() else 1
p = pathlib.Path("/workspace/compras/bf/olheiro_teste_resumo.json")
summary = json.loads(p.read_text()) if p.exists() else {}
deals = summary.get("deals") or []
out = {
    "exitCode": ex,
    "when": summary.get("when"),
    "lidos": summary.get("lidos"),
    "n_rows": summary.get("n_rows"),
    "falharam": summary.get("falharam") or [],
    "deals": deals,
}
pathlib.Path("/tmp/olheiro_run_latest.summary.json").write_text(
    json.dumps(out, ensure_ascii=False)
)
if ex != 0 and not deals:
    print("FALHA na varredura olheiro-precos-bf, exit=" + str(ex))
    log = pathlib.Path("/tmp/olheiro_run_latest.log")
    if log.exists():
        print(log.read_text(errors="replace")[-2000:])
elif deals:
    print("DEALS_NOVOS", len(deals))
    print("Alerta curto em PT-BR, minusculo, para o Matheus neste chat (nao envie em outro canal):")
    for d in deals:
        preco = ("%.2f" % float(d["preco"])).replace(".", ",")
        alvo = "%.0f" % float(d["alvo"])
        hist = ("%.2f" % float(d["hist"])).replace(".", ",")
        print(
            "- "
            + d["modelo"]
            + ": R$"
            + preco
            + " na "
            + d["loja"]
            + " (alvo R$"
            + alvo
            + ", menor historico R$"
            + hist
            + ") "
            + d["link"]
        )
