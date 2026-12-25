# Faux serveur Icecast pour tester la diffusion sans vrai serveur.
# Usage : python3 tools/faux_icecast.py <fichier_de_sortie.mp3> <port>
# Mot de passe attendu : source / hackme. Le flux reçu est écrit dans le fichier, le journal dans <fichier>.log
import socket, threading, sys, urllib.parse, time
out = sys.argv[1]
log = open(out + '.log', 'a', buffering=1)
def handle(c):
    f = c.makefile('rb')
    line = f.readline().decode(errors='replace').strip()
    hdrs = []
    while True:
        l = f.readline().decode(errors='replace').strip()
        if not l: break
        hdrs.append(l)
    if line.startswith('GET /status-json.xsl'):
        b = b'{"icestats":{"source":{"listenurl":"http://127.0.0.1:%d/live","listeners":7}}}' % int(sys.argv[2])
        c.sendall(b'HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: %d\r\n\r\n' % len(b) + b); c.close(); return
    if line.startswith('GET /admin/metadata'):
        q = urllib.parse.parse_qs(urllib.parse.urlparse(line.split()[1]).query)
        log.write(f"META {q.get('song')} auth={'Authorization: Basic c291cmNlOmhhY2ttZQ==' in hdrs}\n")
        c.sendall(b'HTTP/1.0 200 OK\r\n\r\n<ok/>'); c.close(); return
    log.write(f"SOURCE {line} {hdrs}\n")
    if 'Authorization: Basic c291cmNlOmhhY2ttZQ==' not in hdrs:
        c.sendall(b'HTTP/1.1 401 Unauthorized\r\n\r\n'); c.close(); return
    c.sendall(b'HTTP/1.1 200 OK\r\n\r\n')
    n = 0
    with open(out, 'ab') as o:
        while True:
            d = f.read1(65536)
            if not d: break
            o.write(d); n += len(d)
    log.write(f"CLOSED after {n} bytes\n")
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('127.0.0.1', int(sys.argv[2]))); s.listen(5)
while True:
    c, _ = s.accept(); threading.Thread(target=handle, args=(c,), daemon=True).start()
