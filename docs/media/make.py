"""Draws the README pictures and the demo video from real askzip output.

    uv run --with fonttools --with brotli --with uharfbuzz python docs/media/make.py FONTS_DIR video-en-dark

FONTS_DIR holds Anybody.woff2, IBMPlexMono-{Regular,SemiBold}.otf and IBMPlexSans-{Regular,SemiBold,Bold}.otf
(all OFL). Anybody has no Turkish letters, so sentences use Plex Sans.
Needs rsvg-convert and ffmpeg for the video. Text is drawn as outlines, so the SVGs
look the same everywhere.
"""

import io
import json
import subprocess
import sys
import tempfile
from functools import lru_cache
from pathlib import Path

import uharfbuzz as hb
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

HERE = Path(__file__).resolve().parent
FONTS = Path(sys.argv[1])
DATA = json.loads((HERE / "demo.json").read_text("utf-8"))


def face(name):
    f = TTFont(FONTS / name)
    f.flavor = None
    b = io.BytesIO()
    f.save(b)
    return hb.Face(hb.Blob(b.getvalue()))


FACES = {"display": face("Anybody.woff2"), "mono": face("IBMPlexMono-Regular.otf"), "monob": face("IBMPlexMono-SemiBold.otf"),
         "sans": face("IBMPlexSans-Regular.otf"), "sans6": face("IBMPlexSans-SemiBold.otf"), "sans7": face("IBMPlexSans-Bold.otf")}

THEMES = {
    "light": dict(bg="#FFFFFF", ink="#17202B", muted="#5D6878", rule="#C9D1DC", fill="#2B54D9", soft="#DCE4FB", faint="#EEF1F5", ok="#1F8A5B"),
    "dark": dict(bg="#0D1117", ink="#E7ECF3", muted="#8C97A8", rule="#3A4555", fill="#7A97FF", soft="#22305A", faint="#1A212C", ok="#4CC38A"),
}


@lru_cache(maxsize=None)
def shape(s, font, size, wght, wdth):
    if not s:
        return "", 0.0
    f = hb.Font(FACES[font])
    if font == "display":
        f.set_variations({"wght": wght, "wdth": wdth})
    buf = hb.Buffer()
    buf.add_str(s)
    buf.guess_segment_properties()
    hb.shape(f, buf, {"kern": True, "liga": False})
    scale = size / FACES[font].upem
    pen_x, paths = 0.0, []
    for info, pos in zip(buf.glyph_infos, buf.glyph_positions):
        sp = SVGPathPen(None, ntos=lambda v: f"{v:.1f}".rstrip("0").rstrip("."))
        tp = TransformPen(sp, (scale, 0, 0, -scale, pen_x + pos.x_offset * scale, -pos.y_offset * scale))
        f.draw_glyph_with_pen(info.codepoint, tp)
        if sp.getCommands():
            paths.append(sp.getCommands())
        pen_x += pos.x_advance * scale
    return " ".join(paths), pen_x


def text(s, x, y, size, color, font="display", wght=400, wdth=100, anchor="start", opacity=1):
    if font == "sans":
        font = "sans7" if wght >= 680 else "sans6" if wght >= 560 else "sans"
    d, w = shape(s, font, size, wght, wdth)
    if anchor == "end":
        x -= w
    elif anchor == "middle":
        x -= w / 2
    op = f' opacity="{opacity:.3f}"' if opacity < 1 else ""
    return f'<path transform="translate({x:.1f} {y:.1f})" fill="{color}"{op} d="{d}"/>', w


def width(s, size, font="display", wght=400, wdth=100):
    return shape(s, font, size, wght, wdth)[1]


def svg(w, h, body, title="", bg=None):
    back = f'<rect width="{w}" height="{h}" fill="{bg}"/>' if bg else ""
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img"><title>{title}</title>{back}{body}</svg>'


def mb(n):
    return f"{n / 1e6:.1f} MB"


# ---------- README hero: what fits in the file ----------

def bars(c, x0, y0, scale, rows, label_w, size=15):
    out = []
    for i, (label, parts, note, strong) in enumerate(rows):
        y = y0 + i * 40
        t, _ = text(label, x0, y + 17, size, c["ink"] if strong else c["muted"], wght=640 if strong else 460)
        out.append(t)
        x = x0 + label_w
        for n, kind in parts:
            w = n * scale
            fill = {"text": c["fill"], "index": c["ok"], "plain": c["rule"], "raw": c["faint"]}[kind]
            out.append(f'<rect x="{x:.1f}" y="{y}" width="{max(w - 1.5, 1):.1f}" height="24" fill="{fill}"/>')
            x += w
        t, _ = text(note, x + 10, y + 17, 13.5, c["ink"] if strong else c["muted"], wght=560 if strong else 430)
        out.append(t)
    return "".join(out)


def hero(c, d):
    s = d["sizes"]
    out = []
    t, w = text("askzip", 0, 70, 70, c["ink"], wght=820, wdth=124)
    out.append(t)
    t, _ = text("Zip it. Ask it.", w + 22, 70, 30, c["fill"], wght=640, wdth=110)
    out.append(t)
    for i, line in enumerate(["A folder of text in one file. Smaller than a zip, and it answers", "questions in many languages without being unpacked."]):
        t, _ = text(line, 2, 116 + i * 28, 20, c["ink"], wght=400, wdth=98)
        out.append(t)
    scale = 600 / s["raw"]
    rows = [
        ("Wikipedia", [(s["raw"], "raw")], f"{mb(s['raw'])}, 490 articles", False),
        ("zip -9", [(s["zip"], "plain")], f"{mb(s['zip'])}, finds nothing", False),
        ("xz -9e", [(s["xz"], "plain")], f"{mb(s['xz'])}, finds nothing", False),
        ("askzip", [(s["text"], "text"), (s["index"], "index")], f"{mb(s['askz'])}, answers questions", True),
    ]
    out.append(bars(c, 2, 186, scale, rows, 100))
    y = 186 + 4 * 40 + 8
    for i, (kind, label) in enumerate([("text", "compressed text, every block opens alone"), ("index", "index of meaning and words")]):
        x = 102 + i * 330
        out.append(f'<rect x="{x}" y="{y}" width="12" height="12" fill="{c["fill"] if kind == "text" else c["ok"]}"/>')
        t, _ = text(label, x + 20, y + 11, 13.5, c["muted"], wght=440)
        out.append(t)
    return 880, y + 26, "".join(out)


# ---------- README: how a question is answered ----------

def flow(c, d):
    out = []
    steps = [
        ("1", "Read the index", "About 50 bytes of meaning per passage,", "plus which blocks hold which words."),
        ("2", "Open a few blocks", f"About {d['opened']} of {d['blocks']} blocks of 16 KB,", "each one decompressed on its own."),
        ("3", "Rank exactly", "The model reads the candidates again", "and points at the closest sentence."),
    ]
    for i, (n, head, a, b) in enumerate(steps):
        x = i * 296
        out.append(f'<circle cx="{x + 16}" cy="22" r="16" fill="{c["fill"]}"/>')
        t, _ = text(n, x + 16, 29, 18, c["bg"], wght=760, anchor="middle")
        out.append(t)
        t, _ = text(head, x + 44, 29, 19, c["ink"], wght=680, wdth=108)
        out.append(t)
        for j, line in enumerate((a, b)):
            t, _ = text(line, x, 62 + j * 21, 14, c["muted"], wght=430)
            out.append(t)
        if i < 2:
            out.append(f'<path d="M{x + 262} 22 h18 m-6 -6 l6 6 l-6 6" fill="none" stroke="{c["rule"]}" stroke-width="2"/>')
    return 880, 96, "".join(out)


def write_pictures():
    d = DATA
    for name, make, title in [
        ("hero", hero, "askzip: 15.6 MB of Wikipedia in 5.6 MB with a search index, smaller than zip at 6.1 MB."),
        ("flow", flow, "How a question is answered: read the small index, open a few blocks, rank exactly."),
    ]:
        for theme, c in THEMES.items():
            w, h, body = make(c, d)
            # A card of its own colour, so the picture reads on a white or a black page.
            pad = 36
            card = (f'<rect x="0.5" y="0.5" width="{w + 2 * pad - 1}" height="{h + 2 * pad - 1}" rx="14" '
                    f'fill="{c["bg"]}" stroke="{c["rule"]}"/><g transform="translate({pad} {pad})">{body}</g>')
            (HERE / f"{name}-{theme}.svg").write_text(svg(w + 2 * pad, h + 2 * pad, card, title))


# ---------- demo video ----------

W, H, FPS = 1280, 720, 30
MONO = 23
LINE = 33


def ease(t):
    t = min(max(t, 0), 1)
    return 1 - (1 - t) ** 3


class Timeline:
    """Builds a list of events; each draws itself for a time t."""

    def __init__(self):
        self.t = 0.0
        self.items = []

    def add(self, dur, fn):
        self.items.append((self.t, dur, fn))
        self.t += dur


def terminal_frame(c, lines, cursor, caption, top_label):
    out = [f'<rect width="{W}" height="{H}" fill="{c["bg"]}"/>']
    out.append(f'<rect x="60" y="92" width="{W - 120}" height="{H - 190}" rx="14" fill="{c["faint"]}"/>')
    for i, col in enumerate(("#FF5F57", "#FEBC2E", "#28C840")):
        out.append(f'<circle cx="{88 + i * 22}" cy="118" r="6" fill="{col}"/>')
    t, _ = text(top_label, W / 2, 124, 15, c["muted"], font="mono", anchor="middle")
    out.append(t)
    y = 172
    for parts in lines:
        x = 92
        for s, kind in parts:
            color, font = {
                "prompt": (c["fill"], "monob"), "cmd": (c["ink"], "mono"), "out": (c["ink"], "mono"),
                "dim": (c["muted"], "mono"), "path": (c["fill"], "monob"), "hit": (c["ink"], "monob"), "ok": (c["ok"], "monob"),
            }[kind]
            t, w = text(s, x, y, MONO, color, font=font)
            out.append(t)
            x += w
        y += LINE
    if cursor is not None:
        x, row = cursor
        out.append(f'<rect x="{x:.1f}" y="{172 + row * LINE - 19}" width="11" height="24" fill="{c["ink"]}" opacity="0.8"/>')
    if caption:
        s, a = caption
        t, _ = text(s, W / 2, H - 44, 30, c["ink"], font="sans", wght=600, anchor="middle", opacity=a)
        out.append(t)
    return "".join(out)


def wrap(s, n):
    words, lines, cur = s.split(" "), [], ""
    for w in words:
        if len(cur) + len(w) + 1 > n and cur:
            lines.append(cur)
            cur = w
        else:
            cur = (cur + " " + w).strip()
    lines.append(cur)
    return lines


def build_video(lang, c):
    d = DATA
    cap = d["captions"][lang]
    tl = Timeline()
    shown = []  # finished lines
    state = {"typing": None, "cursor": None, "caption": None}
    cols = 80

    def type_cmd(s, dur):
        start = len(shown)

        def fn(t, k):
            n = int(len(s) * min(t / dur, 1))
            line = [("$ ", "prompt"), (s[:n], "cmd")]
            return line, (92 + width("$ " + s[:n], MONO, "mono"), start)

        tl.add(dur + 0.35, ("type", s, fn))

    def show(lines_, dur):
        tl.add(dur, ("show", lines_))

    def clear():
        tl.add(0, ("clear",))

    def caption(s, dur):
        tl.add(dur, ("caption", s))

    # Scenes
    caption(cap["intro"], 2.6)
    type_cmd("askzip pack wiki/", 1.0)
    show([[("reading 22,768 passages", "dim")]], 1.2)
    show([[("wiki.askz", "path"), (f"  490 files, {mb(d['sizes']['raw'])} -> {mb(d['sizes']['askz'])}, checked", "out")]], 0.6)
    caption(cap["pack"], 3.4)
    clear()
    for q in d["questions"]:
        type_cmd(f'askzip ask wiki.askz "{q["q"]}"', 1.6)
        res = [[]]
        res.append([(q["path"], "path")])
        for i, s in enumerate(q["lines"]):
            for j, part in enumerate(wrap(s, cols - 2)):
                res.append([("  " + part, "hit" if i == q["best"] else "dim")])
        res.append([])
        res.append([(f"{q['ms']} ms, opened {q['opened']} of {d['blocks']} blocks", "dim")])
        show(res, 0.5)
        caption(cap[q["cap"]], 3.6)
        clear()
    caption(cap["outro"], 3.0)
    tl.add(0.6, ("end",))

    total = tl.t
    frames = int(total * FPS)

    def frame(i):
        now = i / FPS
        lines, cursor, cap_ = [], None, None
        for start, dur, item in tl.items:
            if start > now:
                break
            kind = item[0]
            local = now - start
            if kind == "clear":
                lines = []
            elif kind == "type":
                line, cur = item[2](local, None)
                if local < dur:
                    cursor = (cur[0], len(lines))
                    lines = lines + [line]
                else:
                    lines = lines + [line]
                    cursor = None
            elif kind == "show":
                lines = lines + item[1]
            elif kind == "caption":
                a = ease(local / 0.35) if local < dur else 0
                if local < dur:
                    fade = min(1, (dur - local) / 0.3)
                    cap_ = (item[1], a * fade)
            elif kind == "end":
                pass
        # Outro card
        if now >= total - 3.6:
            a = ease((now - (total - 3.6)) / 0.5)
            body = [f'<rect width="{W}" height="{H}" fill="{c["bg"]}"/>']
            t, w = text("askzip", W / 2, 330, 120, c["ink"], wght=820, wdth=124, anchor="middle", opacity=a)
            body.append(t)
            t, _ = text(cap["outro"], W / 2, 410, 36, c["fill"], font="sans", wght=600, anchor="middle", opacity=a)
            body.append(t)
            t, _ = text("github.com/mgolcu00/askzip", W / 2, 470, 24, c["muted"], font="mono", anchor="middle", opacity=a)
            body.append(t)
            return svg(W, H, "".join(body))
        visible = lines[-14:]
        return svg(W, H, terminal_frame(c, visible, cursor if cursor and len(lines) <= 14 else None, cap_, "askzip — offline"))

    return frames, frame


def render(lang, theme, to):
    c = THEMES[theme]
    frames, frame = build_video(lang, c)
    out = Path(to) / f"demo-{lang}-{theme}"
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        last = None
        for i in range(frames):
            s = frame(i)
            if s == last:
                (tmp / f"{i:05d}.png").hardlink_to(tmp / f"{i - 1:05d}.png")
                continue
            last = s
            (tmp / "f.svg").write_text(s)
            subprocess.run(["rsvg-convert", "-w", str(W), "-h", str(H), "-o", str(tmp / f"{i:05d}.png"), str(tmp / "f.svg")], check=True)
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-framerate", str(FPS), "-i", str(tmp / "%05d.png"),
                        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18", "-movflags", "+faststart", f"{out}.mp4"], check=True)
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", f"{out}.mp4", "-vf",
                        "fps=15,scale=960:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=64[p];[b][p]paletteuse=dither=none",
                        f"{out}.gif"], check=True)
    print(out, frames, "frames")


def tweet_card(c):
    d = DATA["sizes"]
    out = [f'<rect width="1600" height="900" fill="{c["bg"]}"/>']
    t, _ = text("askzip", 100, 190, 120, c["ink"], wght=840, wdth=124)
    out.append(t)
    for i, line in enumerate(DATA["card_tr"]):
        t, _ = text(line, 104, 292 + i * 66, 50, c["ink"] if i == 0 else c["fill"], font="sans", wght=600)
        out.append(t)
    scale = 1000 / d["raw"]
    y0 = 500
    rows = [("Ham", d["raw"], "raw", f"{mb(d['raw'])}".replace(".", ",")), ("zip", d["zip"], "plain", f"{mb(d['zip'])}".replace(".", ",") + ", arama yok"),
            ("askzip", d["askz"], "text", f"{mb(d['askz'])}".replace(".", ",") + ", soruyu cevaplar")]
    for i, (label, n, kind, note) in enumerate(rows):
        y = y0 + i * 92
        t, _ = text(label, 104, y + 42, 34, c["ink"] if kind == "text" else c["muted"], font="sans", wght=700 if kind == "text" else 400)
        out.append(t)
        if kind == "text":
            tw = d["text"] * scale
            out.append(f'<rect x="300" y="{y}" width="{tw:.0f}" height="60" fill="{c["fill"]}"/>')
            out.append(f'<rect x="{300 + tw + 3:.0f}" y="{y}" width="{d["index"] * scale - 3:.0f}" height="60" fill="{c["ok"]}"/>')
        else:
            out.append(f'<rect x="300" y="{y}" width="{n * scale:.0f}" height="60" fill="{c["faint"] if kind == "raw" else c["rule"]}"/>')
        t, _ = text(note, 300 + n * scale + 22, y + 41, 30, c["ink"] if kind == "text" else c["muted"], font="sans", wght=600 if kind == "text" else 400)
        out.append(t)
    return svg(1600, 900, "".join(out))


def write_card(to):
    for theme in ("light", "dark"):
        p = Path(to) / f"card-tr-{theme}"
        p.with_suffix(".svg").write_text(tweet_card(THEMES[theme]))
        subprocess.run(["rsvg-convert", "-w", "1600", "-o", f"{p}.png", f"{p}.svg"], check=True)
        p.with_suffix(".svg").unlink()


if __name__ == "__main__":
    # make.py FONTS [pictures] [card] [video-LANG-THEME ...] [--to FOLDER]
    args = sys.argv[2:] or ["pictures"]
    to = HERE
    if "--to" in args:
        to = args[args.index("--to") + 1]
        args = args[: args.index("--to")]
    if "pictures" in args:
        write_pictures()
    if "card" in args:
        write_card(to)
    for v in args:
        if v.startswith("video-"):
            _, lang, theme = v.split("-")
            render(lang, theme, to)
