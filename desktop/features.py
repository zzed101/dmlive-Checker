"""Shared release labels and naming rules for the two desktop builds."""
import re
from functools import lru_cache

DEFAULT = "%date% %show%"
COLUMNS = {"Status": 118, "Recording": 404, "Tour": 239, "ZIP package": 355,
           "Recording type": 136, "File format": 103, "Codec": 92, "Quality": 150}


def folder(pattern, concert):
    if not concert or not pattern or pattern == DEFAULT:
        return concert
    date, show = concert[:10], concert[11:]
    parts = show.split(", ")
    country = parts.pop() if len(parts) > 1 else ""
    state = ""
    if len(parts) >= 3 and (country == "UK" or
            (country in {"USA", "Canada", "Australia"} and len(parts[-1]) <= 3)):
        state = parts.pop()
    city = parts.pop() if len(parts) > 1 else ""
    values = dict(date=date, show=show, venue=", ".join(parts), city=city, state=state, country=country)

    def replace(token):
        name = token[1]
        if name.lower() not in values:
            raise ValueError(f"Unknown field %{name}%")
        value = values[name.lower()]
        return value.upper() if name.isupper() else value

    def optional(group):
        if any(not replace(t) for t in re.finditer(r"%(\w+)%", group[1])):
            return ""
        return group[1]

    if "%date%" not in pattern.lower():
        raise ValueError("Include %date% in the folder name.")
    fmt = re.sub(r"\{([^{}]*)\}", optional, pattern)
    if re.search(r"[%{}]", re.sub(r"%\w+%", "", fmt)):
        raise ValueError("Check the field markers and optional braces.")
    result = re.sub(r"%(\w+)%", replace, fmt).strip()
    if not result or result.startswith(".") or re.search(r"[/\\:\x00-\x1f]", result) or len(result.encode()) > 255:
        raise ValueError("Choose a valid, shorter folder name without path separators.")
    return result


@lru_cache(maxsize=8192)
def properties(name):
    low = name.lower()
    tokens = set(re.split(r"[._-]", low))
    kind = "Unknown"
    for label, keys in [("Matrix", "matrix mtx"), ("Soundboard", "sbd soundboard"),
                        ("Pro-shot", "proshot amazonmusic webcast livestream"),
                        ("FM", "fm prefm"), ("Audience", "aud audience dpa4061 ca14 okmiip km185")]:
        if tokens.intersection(keys.split()) or (label == "Pro-shot" and "amazon.music" in low):
            kind = label
            break
    media = codec = quality = "Unknown"
    flac = re.search(r"flac(16|24)(44|48|88|96|192)", low)
    lossy = re.search(r"(mp3|aac)(\d{2,3})", low)
    video = re.search(r"\b(\d{3,4}[ip]\d{0,2})\b", low)
    if video:
        quality = video[1]
        codec = next((v for k, v in (("h265", "HEVC"), ("h264", "AVC"), ("wmv", "WMV"),
                                     ("dv", "DV"), ("ut", "Ut Video")) if k in tokens), codec)
        media = next((k.upper() for k in ("mkv", "mp4", "avi", "wmv", "flv") if k in tokens), media)
    elif flac:
        media = codec = "FLAC"
        rate = {"44": "44.1", "88": "88.2"}.get(flac[2], flac[2])
        quality = f"{flac[1]} bit / {rate} kHz"
    elif lossy:
        codec = lossy[1].upper()
        if codec == "MP3":
            media = codec
        quality = lossy[2] + " kbps"
    elif "flac" in tokens:
        media = codec = "FLAC"
    return kind, media, codec, quality


def suggestions(base, tours):
    def words(value):
        return {s for s in re.findall(r"[a-z0-9]+", value.lower())
                if s not in {"tour", "world", "the", "of", "a", "and", "dm"} and not s.isdigit()}
    result = {}
    paths = [p for p in base.glob("*") if not p.is_symlink() and p.is_dir()]
    for tour in tours:
        matches = [p for p in paths if words(tour) and words(tour) == words(p.name)
                   and (not re.search(r"\d{4}", p.name) or
                        set(re.findall(r"\d{4}", tour)) & set(re.findall(r"\d{4}", p.name)))]
        if len(matches) == 1:
            result[tour] = matches[0].name
    return {tour: path for tour, path in result.items() if list(result.values()).count(path) == 1}


def size(n):
    if n is None:
        return "Unknown"
    if n < 1024:
        return f"{n} B"
    return f"{n/2**30:.2f} GB" if n >= 2**30 else f"{n/2**20:.2f} MB"


def band(n):
    if not n:
        return "Unknown"
    for limit, name in [(100, "Under 100 MB"), (500, "100–<500 MB"), (1024, "500 MB–<1 GB"), (5120, "1–<5 GB")]:
        if n < limit * 2**20:
            return name
    return "5 GB or more"


def medium(name):
    tokens = re.split("[._ -]", name.casefold())
    for tag in ("Cassette", "DAT", "MiniDV", "MiniDisc", "Tape", "VHS", "Betacam", "Hi8"):
        if tag.lower() in tokens:
            return tag
    return "Unknown"


def folder_sizes(pending):
    import os
    from zipfile import ZipFile, BadZipFile
    result = {}
    for key, paths in pending.items():
        result[key] = None
        try:
            directory = next((p for p in paths if p.is_dir()), None)
            if directory:
                def fail(e):
                    raise e
                result[key] = sum(os.stat(os.path.join(root, f), follow_symlinks=False).st_size
                                  for root, _, files in os.walk(directory, onerror=fail) for f in files)
            elif paths:
                with ZipFile(paths[0]) as z:
                    result[key] = sum(i.file_size for i in z.infolist())
        except (OSError, BadZipFile):
            pass
    return result
