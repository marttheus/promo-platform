#!/usr/bin/env bash
# novos.sh <telegram|precos> : imprime candidatos ainda nao consumidos e marca como consumidos.
# Sem candidatos -> nao imprime NADA (rodada vazia de bot custa quase zero).
case "${1:-}" in telegram|precos) ;; *) echo "uso: novos.sh <telegram|precos>" >&2; exit 2;; esac
BF="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 - "$BF/candidatos/$1.jsonl" "$BF/state/novos_$1.offset" <<'PY'
import fcntl, os, sys
f, cur = sys.argv[1], sys.argv[2]
if not os.path.exists(f):
    sys.exit(0)
with open(cur + ".lock", "a") as lk:
    fcntl.flock(lk, fcntl.LOCK_EX)
    try:
        off = int(open(cur).read().strip() or 0)
    except (FileNotFoundError, ValueError):
        off = 0
    size = os.path.getsize(f)
    if size < off:
        off = 0  # arquivo truncado/recriado
    if size == off:
        sys.exit(0)
    with open(f, "rb") as fh:
        fh.seek(off)
        data = fh.read(size - off)
    end = data.rfind(b"\n") + 1  # so linhas completas
    if end == 0:
        sys.exit(0)
    sys.stdout.write(data[:end].decode("utf-8", "replace"))
    with open(cur + ".tmp", "w") as o:
        o.write(str(off + end))
    os.replace(cur + ".tmp", cur)
PY
