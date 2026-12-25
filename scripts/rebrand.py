#!/usr/bin/env python3
"""Turn a Kaku source tree into Tanku: names, folders, variables, bundle ID.

Tanku is a fork of tw93/Kaku. Run this on a clean checkout of a newer Kaku
before merging it, so the merge shows only real changes and no name conflicts:

    git switch -c upstream-tanku upstream/main
    <copy this script in>  python3 scripts/rebrand.py  &&  git commit -am "Kaku <version> as Tanku"
    git switch main && git merge upstream-tanku

Do not run it on Tanku's own branches: they name Kaku on purpose in places (the
shell files that share a Mac with it, the credits). What must keep the Kaku name is in PROTECTED (crates,
the `kaku` terminfo entry, theme names, the relay's wire protocol, links and
credits) and SKIP.
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

SKIP = re.compile(
    r"^(deps/|crates/wezterm-version/|assets/vendor/|assets/fonts/|crates/kaku-relay/|crates/kaku-remote/assets/"
    r"|skills/|\.agents/|\.claude/references/|\.github/(FUNDING|RELEASE_NOTES)|README|LICENSE|NOTICE|CONTRIBUT"
    r"|docs/(incidents|config-versions|release-)|scripts/rebrand\.py$"
    r"|(.*/)?Cargo\.(toml|lock)$|kaku-gui/src/termwindow/(link_corpus|wrapped_link)\.rs$)"
)
TEXT = {
    ".rs", ".lua", ".sh", ".zsh", ".fish", ".py", ".json", ".plist", ".sdef",
    ".entitlements", ".md", ".toml", ".txt", ".yml", ".html", ".js", "",
}  # fmt: skip

PROTECTED = re.compile(
    "|".join(
        [
            # Crates, their folders and the GUI binary.
            r"kaku[-_]gui(?:_lib)?",
            r"KAKU-GUI|Kaku-GUI",
            r"\bkaku_theme\b",
            r"CARGO_BIN_EXE_kaku",
            r"kaku_(?:remote|ai_utils|unicode_names)(?=::|\b)",
            r"kaku-remote(?!(?:-relay)?\.json)",
            r"kaku-(?:relay|ai-utils|unicode-names|web|share)",
            r"(?<![\w-])kaku::",
            r"-p kaku\b",
            r"\bterm kaku(?= kaku-gui)",
            r"kaku/(?:src|tests|Cargo\.toml|AGENTS|`)",
            # The terminfo entry: TERM=kaku.
            r"kaku\.terminfo",
            r"6b/\.?kaku",
            r"termwiz/data/kaku",
            r"-xe kaku",
            r"infocmp kaku",
            r"""get\("TERM"\)[^\n]*"kaku\"""",
            r"TERM(?::-)?\}?[\"']?\s*(?:=|==|!=)\s*[\"']?kaku",
            r"""term\s*==?\s*["']kaku["']""",
            r"""["'`]?kaku["'`]? terminfo""",
            # Themes named in users' configs and in Yazi's flavor folder.
            r"[Kk]aku[ _-](?:[Dd]ark|[Ll]ight)",
            # The relay, its page and its headers.
            r"x-kaku-[a-z]+",
            r"kaku (?:c2h|h2c)",
            r"add_channel\(\"kaku\"",
            r"[a-z.]*kaku\.fun",
            # Upstream.
            r"tw93/[a-z]*/?[Kk]aku(?:ku)?",
            r"tw93/www/kaku",
            r"kakuku",
            # A Unicode script, Mende Kikakui.
            r"(?i:kikakui)",
        ]
    )
)

FIRST = [
    ("fun.tw93.kaku", "me.enf.tanku"),
    ("dev.kaku", "me.enf.tanku"),
    # A four-byte macOS signature.
    ('b"KAKU"', 'b"TNKU"'),
]


# Links the app itself opens or downloads from. Links to one upstream issue in
# a comment keep pointing at Kaku.
OWN_LINKS = re.compile(r"tw93/Kaku(?=(?:/(?:issues|discussions)/)?[\"\\{]|/releases|/blob/main/docs)")


def rename(text: str) -> str:
    for old, new in FIRST:
        text = text.replace(old, new)
    text = OWN_LINKS.sub("enf-alan/Tanku", text)
    out, last = [], 0
    for match in PROTECTED.finditer(text):
        out.append(swap(text[last : match.start()]))
        out.append(match.group(0))
        last = match.end()
    out.append(swap(text[last:]))
    return "".join(out)


def swap(text: str) -> str:
    return text.replace("KAKU", "TANKU").replace("Kaku", "Tanku").replace("kaku", "tanku")


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


def main() -> int:
    submodules = {line.split()[1] for line in git("submodule", "status").splitlines()}
    files = [f for f in git("ls-files", "-z").split("\0") if f and f not in submodules]
    changed = moved = 0
    for name in files:
        path = ROOT / name
        if SKIP.match(name) or path.is_symlink() or path.suffix not in TEXT:
            continue
        try:
            old = path.read_bytes().decode()
        except UnicodeDecodeError:
            continue
        new = rename(old)
        if new != old:
            path.write_bytes(new.encode())
            changed += 1
    for name in files:
        if not re.match(r"^(assets/(macos|shell-)|scripts/|.*smoke\.sh$)", name) or SKIP.match(name):
            continue
        target = rename(name)
        if target != name:
            (ROOT / target).parent.mkdir(parents=True, exist_ok=True)
            git("mv", name, target)
            moved += 1
    print(f"rebrand: {changed} files changed, {moved} files moved")
    return 0


if __name__ == "__main__":
    sys.exit(main())
