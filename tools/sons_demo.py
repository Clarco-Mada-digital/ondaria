#!/usr/bin/env python3
"""
Crée une vraie petite radio de démonstration, 100 % libre de droits :

  musique/     vrais morceaux de Kevin MacLeod (incompetech.com), licence CC BY 4.0
  jingles/     jingles parlés (« Vous écoutez Ma Radio… ») sur un fond musical
  pubs/        spots publicitaires fictifs
  journal/     un journal par jour, avec la date dans le nom (journal_2026-12-01.mp3)
  feuilleton/  épisodes numérotés (Episode 1, 2, 3…)

Les voix sont synthétisées hors ligne par Piper (voix française « siwis », CC BY 4.0).
Il faut : Python 3, ffmpeg, et une connexion Internet la première fois.

Usage : python3 tools/sons_demo.py <dossier>   (./dev.sh demo le fait pour vous)
"""
import datetime
import json
import os
import shutil
import subprocess
import sys
import urllib.parse
import urllib.request
import venv

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".dev-data/demo")
TOOLS = os.path.join(os.path.dirname(ROOT), "outils")
STATION = sys.argv[2] if len(sys.argv) > 2 else "Ma Radio"
UA = {"User-Agent": "Ondaria-demo/1.0"}

MUSIC = [
    "Carefree", "Airport Lounge", "Funky Chunk", "Wallpaper", "Local Forecast - Elevator",
    "Fluffing a Duck", "Sneaky Snitch", "Monkeys Spinning Monkeys", "Investigations",
    "Life of Riley", "Hep Cats", "Pixel Peeker Polka - faster",
]
MUSIC_URL = "https://incompetech.com/music/royalty-free/mp3-royaltyfree/{}.mp3"
VOICE = "fr_FR-siwis-medium"
VOICE_URL = "https://huggingface.co/rhasspy/piper-voices/resolve/main/fr/fr_FR/siwis/medium/" + VOICE + "{}"

JOURS = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"]
MOIS = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"]


def step(t):
    print(f"\n▸ {t}", flush=True)


def need(cmd):
    if not shutil.which(cmd):
        sys.exit(f"✗ « {cmd} » est nécessaire. Installez-le (ex. : sudo apt install {cmd}) puis relancez.")


def download(url, dest):
    if os.path.exists(dest) and os.path.getsize(dest) > 0:
        return True
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    try:
        req = urllib.request.Request(url, headers=UA)
        with urllib.request.urlopen(req, timeout=120) as r, open(dest + ".part", "wb") as f:
            shutil.copyfileobj(r, f)
        os.replace(dest + ".part", dest)
        return True
    except Exception as e:  # pas de connexion, fichier retiré…
        print(f"  ⚠ {os.path.basename(dest)} : {e}")
        if os.path.exists(dest + ".part"):
            os.remove(dest + ".part")
        return False


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *args], check=True)


def duration(path):
    out = subprocess.run(
        ["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1", path],
        capture_output=True, text=True,
    )
    return float(out.stdout.strip() or 0)


# ------------------------------------------------------------------ Voix (Piper)

def setup_voice():
    """Installe Piper dans un environnement isolé (une seule fois)."""
    env = os.path.join(TOOLS, "piper-venv")
    py = os.path.join(env, "Scripts" if os.name == "nt" else "bin", "python")
    if not os.path.exists(py):
        print("  installation de la synthèse vocale Piper (une seule fois, ~60 Mo)…")
        venv.create(env, with_pip=True)
        subprocess.run([py, "-m", "pip", "install", "-q", "--disable-pip-version-check", "piper-tts"], check=True)
    vdir = os.path.join(TOOLS, "voix")
    ok = all(download(VOICE_URL.format(ext), os.path.join(vdir, VOICE + ext)) for ext in (".onnx", ".onnx.json"))
    if not ok:
        raise RuntimeError("voix introuvable")
    return py, os.path.join(vdir, VOICE + ".onnx")


def say(voice, text, out_wav):
    py, model = voice
    subprocess.run([py, "-m", "piper", "-m", model, "-f", out_wav, "--", text], check=True, capture_output=True)


def voice_over(voice, text, bed, out_mp3, bed_start=8.0, bed_level=0.30, lead=0.8, tail=2.0, title="", artist=""):
    """Une voix posée sur un fond musical, avec fondu d'entrée et de sortie."""
    tmp = out_mp3 + ".voix.wav"
    say(voice, text, tmp)
    total = duration(tmp) + lead + tail
    ffmpeg(
        "-i", bed, "-i", tmp, "-filter_complex",
        f"[0:a]atrim=start={bed_start}:duration={total},asetpts=PTS-STARTPTS,aformat=sample_rates=44100:channel_layouts=stereo,"
        f"afade=t=in:d=0.4,afade=t=out:st={max(0.1, total - 1.6)}:d=1.6,volume={bed_level}[m];"
        f"[1:a]aformat=sample_rates=44100:channel_layouts=stereo,adelay={int(lead * 1000)}:all=1,volume=1.5[v];"
        f"[m][v]amix=inputs=2:duration=first:normalize=0,alimiter=limit=0.9[o]",
        "-map", "[o]", "-b:a", "192k", "-metadata", f"title={title}", "-metadata", f"artist={artist or STATION}", out_mp3,
    )
    os.remove(tmp)


def stinger(bed, out_mp3, start=12.0, length=5.0, title=""):
    """Jingle sans voix (si la synthèse vocale n'est pas disponible)."""
    ffmpeg(
        "-i", bed, "-af",
        f"atrim=start={start}:duration={length},asetpts=PTS-STARTPTS,afade=t=in:d=0.2,afade=t=out:st={length - 1.5}:d=1.5",
        "-b:a", "192k", "-metadata", f"title={title}", "-metadata", f"artist={STATION}", out_mp3,
    )


def date_fr(d):
    return f"{JOURS[d.weekday()]} {d.day if d.day > 1 else '1er'} {MOIS[d.month - 1]} {d.year}"


def main():
    need("ffmpeg")
    need("ffprobe")
    print(f"Radio de démonstration « {STATION} » → {ROOT}")
    # anciens sons de test (bips) d'une version précédente
    for sub in ("musique", "jingles", "pubs", "journal", "feuilleton"):
        d = os.path.join(ROOT, sub)
        if os.path.isdir(d):
            for f in os.listdir(d):
                if f.endswith(".wav"):
                    os.remove(os.path.join(d, f))

    step("Musique libre (Kevin MacLeod, incompetech.com, CC BY 4.0)")
    tracks = []
    for t in MUSIC:
        dest = os.path.join(ROOT, "musique", f"Kevin MacLeod - {t}.mp3")
        if download(MUSIC_URL.format(urllib.parse.quote(t)), dest):
            tracks.append(dest)
            print(f"  ✓ {t}")
    if len(tracks) < 3:
        sys.exit("✗ Impossible de télécharger la musique (connexion Internet ?)")
    bed = lambda i: tracks[i % len(tracks)]

    step("Voix française libre (Piper, voix « siwis », CC BY 4.0)")
    voice = None
    try:
        voice = setup_voice()
        print("  ✓ prête")
    except Exception as e:
        print(f"  ⚠ synthèse vocale indisponible ({e}) : jingles musicaux seulement, sans pubs ni journal parlés")

    step("Jingles")
    jingles = [
        ("Station", f"Vous écoutez {STATION}."),
        ("La musique qui vous ressemble", f"{STATION}, la musique qui vous ressemble !"),
        ("Bonne humeur", f"Toujours plus de bonne humeur, sur {STATION}."),
        ("Nonstop", f"{STATION}. Les meilleurs titres, sans interruption."),
    ]
    for i, (name, text) in enumerate(jingles):
        out = os.path.join(ROOT, "jingles", f"Jingle - {name}.mp3")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        if voice:
            voice_over(voice, text, bed(i + 2), out, bed_start=20, bed_level=0.38, lead=0.5, tail=1.2, title=f"Jingle {name}")
        else:
            stinger(bed(i + 2), out, title=f"Jingle {name}")
        print(f"  ✓ {name}")

    if voice:
        step("Spots publicitaires (annonceurs fictifs)")
        spots = [
            ("Boulangerie Le Bon Pain", "Envie de croissants tout chauds ? La boulangerie Le Bon Pain vous accueille dès six heures du matin, place du marché. Le Bon Pain : le goût du vrai !"),
            ("Garage Rapide", "Une panne, une révision ? Garage Rapide répare votre voiture dans la journée, devis gratuit. Garage Rapide, on vous remet sur la route !"),
            ("Super Marché Central", "Cette semaine au Super Marché Central : moins vingt pour cent sur tous les fruits et légumes. Super Marché Central, ouvert sept jours sur sept."),
        ]
        for i, (name, text) in enumerate(spots):
            out = os.path.join(ROOT, "pubs", f"Pub - {name}.mp3")
            os.makedirs(os.path.dirname(out), exist_ok=True)
            voice_over(voice, text, bed(i + 5), out, bed_start=30, bed_level=0.22, title=f"Pub {name}", artist=name)
            print(f"  ✓ {name}")

        step("Journal daté (un fichier par jour : la source « Par date » choisit le bon)")
        today = datetime.date.today()
        for k in range(-1, 6):
            d = today + datetime.timedelta(days=k)
            out = os.path.join(ROOT, "journal", f"journal_{d:%Y-%m-%d}.mp3")
            os.makedirs(os.path.dirname(out), exist_ok=True)
            if os.path.exists(out):
                continue
            text = (f"Bonjour à toutes et à tous, voici le journal de {STATION}, nous sommes le {date_fr(d)}. "
                    f"Ceci est un journal de démonstration : il est diffusé automatiquement par Ondaria, "
                    f"qui a choisi ce fichier parce que son nom contient la date du jour. "
                    f"Fin du journal du {date_fr(d)}. Bonne journée !")
            voice_over(voice, text, bed(1), out, bed_start=5, bed_level=0.15, title=f"Journal du {d:%d/%m/%Y}")
            print(f"  ✓ {d:%Y-%m-%d}")

        step("Feuilleton numéroté (la source « Par numéro » enchaîne les épisodes)")
        for n in range(1, 5):
            out = os.path.join(ROOT, "feuilleton", f"Episode {n}.mp3")
            os.makedirs(os.path.dirname(out), exist_ok=True)
            if os.path.exists(out):
                continue
            text = (f"Le feuilleton de {STATION}. Épisode {n}. "
                    + ("Il était une fois une petite radio qui ne perdait jamais ses programmes. " if n == 1 else f"Dans l'épisode {n - 1}, notre radio avait tenu bon malgré la tempête. ")
                    + f"Rendez-vous au prochain épisode !")
            voice_over(voice, text, bed(3), out, bed_start=40, bed_level=0.2, title=f"Feuilleton - épisode {n}")
            print(f"  ✓ épisode {n}")

    with open(os.path.join(ROOT, "CREDITS.txt"), "w", encoding="utf-8") as f:
        f.write("Sons de démonstration d'Ondaria — tous libres de droits\n\n")
        f.write("MUSIQUE\n")
        for t in MUSIC:
            f.write(f'"{t}" Kevin MacLeod (incompetech.com)\nLicensed under Creative Commons: By Attribution 4.0\nhttps://creativecommons.org/licenses/by/4.0/\n\n')
        f.write("VOIX\nSynthèse vocale Piper (https://github.com/OHF-Voice/piper1-gpl), voix fr_FR « siwis » (jeu de données SIWIS, CC BY 4.0).\n")
        f.write("Les annonceurs des spots publicitaires sont fictifs.\n")

    print(f"""
✓ Terminé ! Dans Ondaria :
  1. Bibliothèque › Ajouter :  {ROOT}/musique    (catégorie Musique)
                                {ROOT}/jingles    (catégorie Jingles)
                                {ROOT}/pubs       (catégorie Pubs)
  2. Programmation › Sources :  {ROOT}/journal     règle « Par date »
                                {ROOT}/feuilleton  règle « Par numéro »
  Crédits : {ROOT}/CREDITS.txt""")


if __name__ == "__main__":
    main()
