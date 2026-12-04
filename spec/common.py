"""Shared helpers for BF scripts. Plain HTTP only - never a browser/Telegram Web."""
import csv, fcntl, json, os, re, unicodedata
from datetime import datetime, timedelta
from zoneinfo import ZoneInfo

TZ = ZoneInfo("America/Sao_Paulo")
BF = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
COMPRAS = os.path.dirname(BF)
CSV_ALVO = os.path.join(COMPRAS, "precos_alvo.csv")
LOG_ALERTAS = os.path.join(BF, "alertas_enviados.log")
STATE = os.path.join(BF, "state")
CAND = os.path.join(BF, "candidatos")
LOGS = os.path.join(BF, "logs")
for d in (STATE, CAND, LOGS):
    os.makedirs(d, exist_ok=True)

UA = ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
HEADERS = {
    "User-Agent": UA,
    "Accept": "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8",
    "Accept-Language": "pt-BR,pt;q=0.9,en-US;q=0.7,en;q=0.6",
    "Cache-Control": "no-cache",
    "Upgrade-Insecure-Requests": "1",
}


def now():
    return datetime.now(TZ)


def ts(dt=None):
    return (dt or now()).strftime("%Y-%m-%d %H:%M")


def log(name, msg):
    with open(os.path.join(LOGS, name + ".log"), "a") as f:
        f.write(f"{now().strftime('%Y-%m-%d %H:%M:%S')} {msg}\n")


def load_json(path, default):
    try:
        with open(path) as f:
            return json.load(f)
    except (FileNotFoundError, json.JSONDecodeError):
        return default


def save_json(path, data):
    tmp = path + ".tmp"
    with open(tmp, "w") as f:
        json.dump(data, f, ensure_ascii=False, indent=1)
    os.replace(tmp, path)


def append_locked(path, lines):
    if not lines:
        return
    with open(path, "a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        f.write("".join(lines))
        f.flush()
        fcntl.flock(f, fcntl.LOCK_UN)


def norm(s):
    s = unicodedata.normalize("NFKD", s or "")
    return "".join(c for c in s if not unicodedata.combining(c))


def brl(s):
    """'3.123,90' -> 3123.9 ; '1.548' -> 1548 ; '79,52' -> 79.52"""
    s = s.strip().rstrip(".,")
    if not s:
        return None
    if "," in s:
        s = s.replace(".", "").replace(",", ".")
    elif re.fullmatch(r"\d{1,3}(\.\d{3})+", s):
        s = s.replace(".", "")
    try:
        return float(s)
    except ValueError:
        return None


def to_float(x):
    try:
        return float(str(x).replace(",", "."))
    except (TypeError, ValueError):
        return None


def load_products():
    """Merge precos_alvo.csv (alvo/menor/fonte) with produtos.json (aliases/urls)."""
    with open(CSV_ALVO, newline="") as f:
        rows = {r["modelo"]: r for r in csv.DictReader(f)}
    pj = load_json(os.path.join(os.path.dirname(__file__), "produtos.json"), {"produtos": []})
    out = []
    for p in pj["produtos"]:
        r = rows.get(p["csv_modelo"])
        if r is None:  # csv renamed? try prefix match
            r = next((v for k, v in rows.items() if k.split("(")[0].strip().lower() == p["csv_modelo"].split("(")[0].strip().lower()), None)
        if r is None:
            log("common", f"WARN produto {p['id']} sem linha no CSV")
            continue
        if re.search(r"n[aã]o alertar na bf|\bREMOVIDO\b", norm(r.get("observacao", "")), re.I):
            continue  # adiado pelo Matheus (ex.: pra dezembro)
        if p.get("ativo") is False or re.search(r"n[aã]o alertar", norm(p.get("nota", "")), re.I):
            continue  # comprado/pausado (marcado em produtos.json)
        alvo = to_float(r["preco_alvo"])
        menor = to_float(r["menor_historico"])
        tetos = [x for x in (alvo, menor * 1.03 if menor else None, p.get("avisar_ate_extra")) if x]
        urls = []
        for u in [r["fonte_url"]] + re.findall(r"https?://[^\s,;)\"]+", r.get("observacao", "")) + p.get("urls_extra", []):
            u = u.rstrip(".")
            if any(h in u for h in ("youtu", "meli.la", "promobit", "pxinxa", "melhorcomprar", "thautec")):
                continue
            if u not in urls:
                urls.append(u)
            if "zoom.com.br/" in u and "/busca/" not in u:
                b = u.replace("www.zoom.com.br", "www.buscape.com.br")
                if b not in urls:
                    urls.append(b)
        urls = [u for u in urls if "zoom.com.br/busca/" not in u]  # busca do Zoom nao tem JSON-LD
        teto = max(tetos) if tetos else None
        if teto and p.get("teto"):
            teto = min(teto, max(p["teto"], alvo or 0))
        out.append(dict(p, modelo=r["modelo"], alvo=alvo, menor=menor,
                        avisar_ate=round(teto, 2) if teto else None, urls=urls))
    return out


def product_matches(p, text):
    t = norm(text)
    fl = re.I
    if any(re.search(x, t, fl) for x in p.get("excluir", [])):
        return False
    if any(re.search(x, t, fl) for x in p.get("forte", [])):
        return True
    return bool(p.get("fraco")) and any(re.search(x, t, fl) for x in p["fraco"]) and \
        all(re.search(x, t, fl) for x in p.get("precisa", []))


_LOG_RX = re.compile(r"^(\d{4}-\d{2}-\d{2} \d{2}:\d{2})\s*\|\s*([^|]*)\|\s*([^|]*)\|\s*([^|]*)\|\s*([^|]*)\|\s*(.*)$")


def read_alert_log(hours=72):
    """Entries of alertas_enviados.log from the last `hours` hours."""
    lim = now() - timedelta(hours=hours)
    out = []
    try:
        with open(LOG_ALERTAS) as f:
            for line in f:
                m = _LOG_RX.match(line.strip())
                if not m:
                    continue
                try:
                    dt = datetime.strptime(m.group(1), "%Y-%m-%d %H:%M").replace(tzinfo=TZ)
                except ValueError:
                    continue
                if dt < lim:
                    continue
                nums = [brl(x) for x in re.findall(r"\d[\d\.]*(?:,\d+)?", m.group(5))]
                out.append({"dt": dt, "bot": m.group(2).strip(), "item": m.group(3).strip(),
                            "loja": m.group(4).strip(), "preco_txt": m.group(5).strip(),
                            "precos": [n for n in nums if n], "link": m.group(6).strip(), "raw": line})
    except FileNotFoundError:
        pass
    return out


def already_alerted(entries, links=(), product=None, price=None, code=None):
    for e in entries:
        if e["link"] and any(l and l.rstrip("/") == e["link"].rstrip("/") for l in links):
            return True
        if code and re.search(r"(?<![A-Z0-9])" + re.escape(code.upper()) + r"(?![A-Z0-9])", e["raw"].upper()):
            return True
        if product and (e["item"] == product.get("modelo") or product_matches(product, e["item"])):
            if price is None or any(abs(n - price) <= max(1.0, 0.01 * price) or n <= price for n in e["precos"] if n > 50):
                return True
    return False
