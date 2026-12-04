import re,html,json,subprocess,datetime,os,concurrent.futures as cf
BR=datetime.timezone(datetime.timedelta(hours=-3))
now=datetime.datetime.now(datetime.timezone.utc)
nb=now.astimezone(BR)
if nb>datetime.datetime(2026,11,28,23,59,tzinfo=BR):
    print("PRAZO ENCERRADO: pausar a rotina olheiro-telegram-bf e parar, sem mensagem ao Matheus"); raise SystemExit
B='/workspace/compras/bf/'
try: chs=[re.sub(r'^(https?://)?t\.me/(s/)?','',l.strip().lstrip('@')) for l in open(B+'canais_publicos.txt') if l.strip() and not l.strip().startswith('#')]
except: chs=[]
if not chs: raise SystemExit
try: st=json.load(open(B+'estado_olheiro_telegram.json'))
except: st={}
log=open(B+'alertas_enviados.log').read().lower() if os.path.exists(B+'alertas_enviados.log') else ''
def get(c):
    try: return c,subprocess.run(['curl','-sL','-m','20','-A','Mozilla/5.0 (X11; Linux x86_64) Chrome/120','https://t.me/s/'+c],capture_output=True,text=True).stdout
    except: return c,''
prod=re.compile(r'm75h|c7k|c7l|p7l|c6k|qned ?(80|70)|65qned|oled ?65|65b5|b5 |u6q|65u6|lorenzetti|prosocks|ultragrip|corength|domyos|bravus|liveup|mach ?3|mach3|gillette',re.I)
cup=re.compile(r'cupom|cupon',re.I)
big=re.compile(r'amazon|mercado ?livre|magalu|magazine|casas ?bahia|fast ?shop|carrefour|kabum',re.I)
out=[]
with cf.ThreadPoolExecutor(10) as ex:
  for c,h in ex.map(get,chs):
    if len(h)<5000:
        st.setdefault(c,{})['erro']=now.isoformat(); continue
    last=st.get(c,{}).get('ultimo_id'); mx=last or 0
    for p in re.split(r'(?=data-post=")',h)[1:]:
        m=re.match(r'data-post="[^/]+/(\d+)"',p)
        if not m: continue
        i=int(m.group(1)); mx=max(mx,i)
        d=re.search(r'datetime="([^"]+)"',p)
        t=datetime.datetime.fromisoformat(d.group(1)) if d else now
        if last is not None and i<=last: continue
        if last is None and (now-t).total_seconds()>7200: continue
        tx=re.search(r'js-message_text[^>]*>(.*?)</div>',p,re.S)
        tx=html.unescape(re.sub(r'<br/?>',' ',tx.group(1))) if tx else ''
        tx=re.sub(r'<a [^>]*href="([^"]+)"[^>]*>.*?</a>',r' \1 ',tx); tx=re.sub(r'<[^>]+>','',tx)
        code=re.findall(r'cupom:?\s*([A-Z0-9]{5,})',tx)
        newcode=[x for x in code if x.lower() not in log]
        if prod.search(tx) or (cup.search(tx) and big.search(tx) and newcode):
            out.append((c,i,t.astimezone(BR).strftime('%d/%m %H:%M'),tx[:350]))
    st[c]={'ultimo_id':mx,'lida':now.isoformat()}
json.dump(st,open(B+'estado_olheiro_telegram.json','w'),indent=1)
for o in out: print(o)
if out: print("CRITERIO: produto da lista <= alvo (precos_alvo.csv) ou cupom forte c/ validade eletro/TV/cozinha; dedupe vs alertas_enviados.log; registrar com flock; alerta curto pt-br minusculo")

