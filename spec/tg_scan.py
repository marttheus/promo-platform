#!/usr/bin/env python3
"""tg_scan: le a previa publica t.me/s/<canal> (HTTP puro, NUNCA Telegram Web/browser), em paralelo.
Posts novos -> casa com produtos.json e com padrao de cupom -> bf/candidatos/telegram.jsonl."""
import json, os, re, sys
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta
import requests
from bs4 import BeautifulSoup
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import common as C

CANAIS = os.path.join(C.BF, "canais_publicos.txt")
STATEF = os.path.join(C.STATE, "tg_scan.json")
OUT = os.path.join(C.CAND, "telegram.jsonl")
MAX_AGE_MIN = int(os.environ.get("TG_MAX_AGE_MIN", "90"))  # ignora posts mais velhos (1a rodada / canal parado)
SLACK = 1.05  # preco do post ate 5% acima do teto vira candidato (bot confere cupom/Pix)

PRICE_RX = re.compile(r"(?:R\$|\bpor\b:?)\s*(?:R\$)?\s*(\d{1,3}(?:\.\d{3})+(?:,\d{1,2})?|\d+(?:,\d{1,2})?)", re.I)
INSTALL_RX = re.compile(r"\d+\s*x\s*(?:de\s*)?$", re.I)
CODE_RX = re.compile(r"(?i:cupo(?:m|ns)|c[oó]digo|code)\s*[:\-]?\s*(?:[^\w\s]{0,3}\s*)?([A-Z0-9][A-Z0-9_\-]{3,20})\b")
CODE_LINE_RX = re.compile(r"^\s*([A-Z][A-Z0-9_\-]{3,20})\s*$", re.M)
LOOSE_CODE_RX = re.compile(r"\b([A-Z]{3,}[A-Z0-9]*\d[A-Z0-9]*)\b")  # BLACK300, INFLU10BLACK
OFF_RS_RX = re.compile(r"R\$\s*(\d{1,3}(?:\.\d{3})*|\d+)(?:,\d{2})?\s*(?:OFF|de desconto|de desc|reais off)", re.I)
OFF_PCT_RX = re.compile(r"(\d{1,2})\s*%\s*(?:OFF|de desconto|de desc)?", re.I)
TIME_RX = re.compile(r"(?:\b(?:[àa]s|a partir d[ae]s?|liberad[oa]s?|libera|hoje|amanh[aã])\s+(?:[01]?\d|2[0-3])\s*(?:h|:)\s*[0-5]?\d?\b)|meia[- ]noite|\b(?:[01]?\d|2[0-3]):[0-5]\d\b", re.I)
COUPON_WORD = re.compile(r"\bcupo(?:m|ns)\b|\bc[oó]digo\b", re.I)
STOP_CODES = {"PIX", "HTTP", "HTTPS", "LINK", "FRETE", "GRATIS", "OFF", "BLACK", "FRIDAY", "PROMO", "OFERTA", "CUPOM", "CUPONS"}


def fetch(user):
    try:
        r = requests.get(f"https://t.me/s/{user}", headers=C.HEADERS, timeout=20)
        if r.status_code != 200:
            return user, None, f"http_{r.status_code}"
        return user, r.text, ""
    except requests.RequestException as e:
        return user, None, type(e).__name__


def parse_posts(h):
    s = BeautifulSoup(h, "lxml")
    out = []
    for m in s.select("div.tgme_widget_message[data-post]"):
        pid = m["data-post"]
        try:
            num = int(pid.rsplit("/", 1)[1])
        except ValueError:
            continue
        t = m.select_one(".tgme_widget_message_text")
        text = t.get_text("\n", strip=True) if t else ""
        tm = m.select_one("time[datetime]")
        dt = datetime.fromisoformat(tm["datetime"]).astimezone(C.TZ) if tm else None
        links = []
        for a in m.select("a[href]"):
            href = a["href"]
            if href.startswith("http") and "t.me/" not in href and href not in links:
                links.append(href)
        out.append({"num": num, "post": pid, "dt": dt, "text": text, "links": links})
    return out


def prices(text):
    res = []
    for m in PRICE_RX.finditer(text):
        pre = text[max(0, m.start() - 12):m.start()]
        if INSTALL_RX.search(pre):
            continue
        v = C.brl(m.group(1))
        if v and v >= 5:
            res.append(v)
    return res


def coupon_info(text):
    codes = [c for c in CODE_RX.findall(text) if c.upper() not in STOP_CODES and not c.isdigit()]
    if COUPON_WORD.search(text):
        codes += [c for c in CODE_LINE_RX.findall(text) + LOOSE_CODE_RX.findall(text)
                  if c not in STOP_CODES and c not in codes]
    off_rs = [C.brl(x) or 0 for x in OFF_RS_RX.findall(text)]
    off_pct = [int(x) for x in OFF_PCT_RX.findall(text)]
    timed = bool(COUPON_WORD.search(text) and TIME_RX.search(text))
    codes = list(dict.fromkeys(codes))
    has_cw = bool(COUPON_WORD.search(text))
    return codes, (max(off_rs, default=0) if has_cw else 0), max(off_pct, default=0), timed


def main():
    users = [u.strip().lstrip("@") for u in open(CANAIS) if u.strip() and not u.startswith("#")]
    state = C.load_json(STATEF, {"last": {}, "emitted": {}})
    if os.environ.get("TG_DRY") == "1" and os.environ.get("TG_FRESH") == "1":
        state = {"last": {}, "emitted": {}}
    with ThreadPoolExecutor(max_workers=10) as ex:
        res = list(ex.map(fetch, users))
    prods = C.load_products()
    alerts = C.read_alert_log(72)
    cutoff = C.now() - timedelta(minutes=MAX_AGE_MIN)
    emitted = {k: v for k, v in state.get("emitted", {}).items()
               if v > (C.now() - timedelta(hours=48)).isoformat()}
    ok, fail, n_new, cands = [], [], 0, []
    for user, h, err in res:
        if h is None:
            fail.append(f"{user}:{err}")
            C.log("tg_scan", f"FALHA {user} {err}")
            continue
        posts = parse_posts(h)
        if not posts:
            fail.append(f"{user}:sem_posts")
            C.log("tg_scan", f"FALHA {user} sem posts (canal privado/inexistente?)")
            continue
        ok.append(user)
        last = state["last"].get(user, 0)
        for p in posts:
            if p["num"] <= last or (p["dt"] and p["dt"] < cutoff) or not p["text"]:
                continue
            n_new += 1
            text = p["text"]
            purl = f"https://t.me/{p['post']}"
            ps = prices(text)
            when = C.ts(p["dt"]) if p["dt"] else ""
            base = {"ts": C.ts(), "post_hora": when, "canal": user, "post_url": purl,
                    "links": p["links"][:5], "texto": text[:700]}
            for pr in prods:
                if not C.product_matches(pr, text):
                    continue
                teto = pr["avisar_ate"]
                rel = [x for x in ps if teto is None or x >= 0.3 * teto]
                preco = min(rel) if rel else None
                if preco is not None and teto and preco > teto * SLACK:
                    continue
                key = f"p|{pr['id']}|{preco}"
                if key in emitted or C.already_alerted(alerts, links=p["links"], product=pr, price=preco):
                    continue
                emitted[key] = C.now().isoformat()
                cands.append(dict(base, tipo="produto", produto_id=pr["id"], modelo=pr["modelo"], preco=preco,
                                  alvo=pr["alvo"], menor_historico=pr["menor"], avisar_ate=teto,
                                  dentro_regra=bool(preco is not None and teto and preco <= teto),
                                  nota=pr.get("nota", "") or ("sem preco no texto" if preco is None else "")))
            codes, off_rs, off_pct, timed = coupon_info(text)
            if off_rs >= 150 or (off_pct >= 10 and codes) or timed:
                key = "c|" + ("|".join(sorted(codes)) if codes else purl)
                if key in emitted or any(C.already_alerted(alerts, code=c) for c in codes) or \
                        C.already_alerted(alerts, links=p["links"]):
                    continue
                emitted[key] = C.now().isoformat()
                cands.append(dict(base, tipo="cupom", codigos=codes, off_reais=off_rs, off_pct=off_pct,
                                  horario_marcado=timed))
        state["last"][user] = max([last] + [p["num"] for p in posts])
    state["emitted"] = emitted
    if os.environ.get("TG_DRY") != "1":  # TG_DRY=1: testa sem gravar nada
        C.append_locked(OUT, [json.dumps(c, ensure_ascii=False) + "\n" for c in cands])
        C.save_json(STATEF, state)
    summary = (f"canais ok {len(ok)}/{len(users)} falhas {fail} | posts novos {n_new} | candidatos "
               f"{len(cands)} (produto {sum(c['tipo']=='produto' for c in cands)}, cupom {sum(c['tipo']=='cupom' for c in cands)})")
    C.log("tg_scan", summary)
    if "-v" in sys.argv:
        print(summary)
        for c in cands:
            print("  CAND", json.dumps({k: c[k] for k in c if k != "texto"}, ensure_ascii=False)[:260])
            print("      ", c["texto"][:200].replace("\n", " / "))


if __name__ == "__main__":
    main()
