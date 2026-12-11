#!/usr/bin/env python3
"""Build the GitHub wiki from the source tree.

    python3 tools/wiki/build.py OUT_DIR

Everything written by hand lives in docs/wiki/:

    pages/*.md            topic pages, copied as they are
    commands/NAME.md      one command page body (front matter + Markdown)
    sysvars/NAME.md       one system variable page body
    images/**             screenshots and diagrams
    since.json            the release each command / variable first shipped in

Everything else is read from the code, so the reference follows the
registry on every release: the registered command names (`CommandRegistration`),
the system variables (`SYSTEM_VARIABLES`), the default aliases (assets/ocad.pgp),
the default keyboard shortcuts (`fn default_bindings`, in
crates/ocs_prefs/src/shortcuts.rs) and the ribbon icons.

Front matter is a few `key: value` lines between `---` lines:

    ---
    summary: Creates straight line segments.
    related: PLINE, ARC, XLINE
    ---

OUT_DIR is the wiki checkout; generated pages and copied images replace what
is there, other files are left alone.
"""

import json
import os
import re
import shutil
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SRC = os.path.join(ROOT, "src")
CRATES = os.path.join(ROOT, "crates")
WIKI = os.path.join(ROOT, "docs", "wiki")
ICONS = os.path.join(ROOT, "assets", "icons")


def read(path):
    with open(path, encoding="utf-8", errors="ignore") as f:
        return f.read()


def rust_sources():
    """The application's sources: src/ and each workspace crate's src/."""
    roots = [SRC] + sorted(
        os.path.join(CRATES, crate, "src")
        for crate in os.listdir(CRATES)
        if os.path.isdir(os.path.join(CRATES, crate, "src"))
    )
    for root in roots:
        for base, _, files in os.walk(root):
            for name in files:
                if name.endswith(".rs"):
                    yield os.path.join(base, name)


class SourceLayoutError(SystemExit):
    """The code no longer has the shape this builder reads. Raised (and so
    printed and exited with) instead of building a wiki that silently misses
    commands or shortcuts; fix the reader below to follow the new layout."""

    def __init__(self, message):
        super().__init__(f"tools/wiki/build.py: {message}")


_SOURCES = None


def sources():
    """{path: text} of every Rust source file, read once."""
    global _SOURCES
    if _SOURCES is None:
        _SOURCES = {path: read(path) for path in rust_sources()}
    return _SOURCES


def where(path, text, pos):
    return f"{os.path.relpath(path, ROOT)}:{text.count(chr(10), 0, pos) + 1}"


def strip_line_comments(text):
    return re.sub(r"//[^\n]*", "", text)


def upper_names(list_body):
    """The command names quoted in the body of a `&[...]` list."""
    return re.findall(r'"([A-Z0-9_-]+)"', strip_line_comments(list_body))


# `const NAME: &[&str] = &[...];`, also `static`, `&'static [&'static str]`
# and the array form `[&str; N] = [...]`.
STR_LIST_CONST = re.compile(
    r"\b(?:const|static)\s+([A-Z][A-Z0-9_]*)\s*:\s*&?\s*(?:'static\s+)?"
    r"\[\s*&\s*(?:'static\s+)?str\s*(?:;[^\]]*)?\]\s*=\s*&?\s*\[(.*?)\]\s*;",
    re.S,
)


def str_list_consts(text):
    """{NAME: [definition bodies]} of the `&str` list constants in a file."""
    out = {}
    for m in STR_LIST_CONST.finditer(text):
        out.setdefault(m.group(1), []).append(m.group(2))
    return out


def resolve_names_const(name, path, text, all_sources, at):
    """The names in the `&str` list constant `name` used by a registration in
    `path`: the file's own constant first, else the one constant of that name
    anywhere in the sources (an imported one)."""
    found = [(path, body) for body in str_list_consts(text).get(name, [])]
    if not found:
        found = [
            (other, body)
            for other, other_text in all_sources.items()
            if name in other_text
            for body in str_list_consts(other_text).get(name, [])
        ]
    lists = {tuple(upper_names(body)) for _, body in found}
    if not found:
        raise SourceLayoutError(
            f"{at}: the command registration names the constant `{name}`, but no "
            f"`const {name}: &[&str] = &[...]` was found in that file or elsewhere in the sources."
        )
    if len(lists) > 1:
        places = ", ".join(sorted({os.path.relpath(p, ROOT) for p, _ in found}))
        raise SourceLayoutError(
            f"{at}: the command registration names the constant `{name}`, which is "
            f"defined more than once with different contents ({places}); cannot tell which one is registered."
        )
    names = list(lists.pop())
    if not names:
        raise SourceLayoutError(f"{at}: the constant `{name}` registered as command names holds no names.")
    return names


def registered_names(all_sources):
    """Every name registered with `CommandRegistration { names: ... }`, where
    `names` is a literal list (`&["LINE", "L"]`) or a `&str` list constant
    (`COMMANDS`, `crate::x::NAMES`) defined in the same file or imported."""
    names = set()
    count = 0
    for path, text in all_sources.items():
        for m in re.finditer(r"\bCommandRegistration\s*\{", text):
            if re.search(r"\bstruct\s*$", text[: m.start()]):
                continue  # the struct's own definition
            at = where(path, text, m.start())
            rest = text[m.end() :]
            literal = re.match(r"\s*names\s*:\s*&\s*\[(.*?)\]", rest, re.S)
            constant = re.match(r"\s*names\s*:\s*&?\s*(?:[A-Za-z_][A-Za-z0-9_]*\s*::\s*)*([A-Z][A-Z0-9_]*)\s*[,}]", rest)
            if literal:
                found = upper_names(literal.group(1))
            elif constant:
                found = resolve_names_const(constant.group(1), path, text, all_sources, at)
            else:
                snippet = " ".join(rest[:80].split())
                raise SourceLayoutError(
                    f"{at}: cannot read the names of this command registration ({snippet!r}); "
                    "expected `names: &[\"...\"]` or `names: SOME_CONST`."
                )
            if not found:
                raise SourceLayoutError(f"{at}: this command registration lists no names.")
            names.update(found)
            count += 1
    if not count:
        raise SourceLayoutError("no `CommandRegistration { names: ... }` found in the sources.")
    return names


def registry():
    """Registered command names and the system variables among them."""
    all_sources = sources()
    names = registered_names(all_sources)
    icons = {}
    for text in all_sources.values():
        for m in re.finditer(r'id:\s*"([A-Z0-9_-]+)"[^}]{0,400}?assets/icons/([\w/.-]+\.svg)', text, re.S):
            icons.setdefault(m.group(1), m.group(2))
    reg = read(os.path.join(CRATES, "ocs_commands", "src", "modules", "registry.rs"))
    # The variable pages: a test (src/commands_tests/variable_pages.rs) keeps
    # them in step with the variables the registry knows.
    sysvars = {
        name[:-3].upper()
        for name in os.listdir(os.path.join(WIKI, "sysvars"))
        if name.endswith(".md")
    }
    icon_alias = dict(
        re.findall(r'\(\s*"([A-Z0-9_-]+)",\s*"([A-Z0-9_-]+)"\s*\)', reg[: reg.index("pub fn command_icon")])
    )
    return names, sysvars, icons, icon_alias


def aliases():
    """command -> [aliases] from the default alias file."""
    out = {}
    for line in read(os.path.join(ROOT, "assets", "ocad.pgp")).splitlines():
        m = re.match(r"\s*([^;,\s]+)\s*,\s*\*(\S+)", line)
        if m:
            out.setdefault(m.group(2).upper(), []).append(m.group(1).upper())
    return out


def function_body(text, start):
    """The text between the braces of the function defined at `start`,
    skipping braces inside string literals (`format!("{ACCEL}+S")`)."""
    i = text.index("{", start)
    depth = 0
    in_string = False
    j = i
    while j < len(text):
        c = text[j]
        if in_string:
            if c == "\\":
                j += 1
            elif c == '"':
                in_string = False
        elif c == '"':
            in_string = True
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return text[i + 1 : j]
        j += 1
    raise SourceLayoutError("unbalanced braces after `fn default_bindings`.")


BINDING = re.compile(r'\(\s*(?:"([^"]+)"\.to_string\(\)|format!\("([^"]+)"\))\s*,\s*"([A-Z0-9_]+)"\s*\)')
PAIR = re.compile(r'\(\s*"([^"]+)"\s*,\s*"([A-Z0-9_]+)"\s*\)')
# `const NAME: &[(&str, &str)] = &[...];`, with the `#[cfg(...)]` before it.
PAIR_LIST_CONST = re.compile(
    r"((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?const\s+([A-Z][A-Z0-9_]*)\s*:\s*&\s*(?:'static\s+)?"
    r"\[\s*\(\s*&\s*(?:'static\s+)?str\s*,\s*&\s*(?:'static\s+)?str\s*\)\s*\]\s*=\s*&\s*\[(.*?)\]\s*;",
    re.S,
)


def default_bindings(all_sources):
    """[(key, command)] of the default key bindings, as on Windows and Linux:
    the list in `fn default_bindings` (ocs_prefs::shortcuts today) plus the
    `&[(&str, &str)]` constants it chains in, taking the variant that is not
    macOS-only where a constant is defined per platform."""
    defs = [
        (path, text, m.start())
        for path, text in all_sources.items()
        for m in re.finditer(r"\bfn\s+default_bindings\s*\(", text)
    ]
    if len(defs) != 1:
        found = ", ".join(where(p, t, pos) for p, t, pos in defs) or "none"
        raise SourceLayoutError(
            f"expected exactly one `fn default_bindings` (the default key bindings) in the sources, found {found}."
        )
    path, text, start = defs[0]
    at = where(path, text, start)
    body = strip_line_comments(function_body(text, start))
    out = []
    for plain, formatted, cmd in BINDING.findall(body):
        out.append(((plain or formatted).replace("{ACCEL}", "CTRL"), cmd))
    unread = len(re.findall(r'"[A-Z0-9_]+"\s*\)', body)) - len(out)
    if not out or unread:
        raise SourceLayoutError(
            f"{at}: read {len(out)} key bindings but {unread} entries of `default_bindings` have "
            'another shape; expected `("KEY".to_string(), "COMMAND")` or `(format!("{ACCEL}+KEY"), "COMMAND")`.'
        )
    consts = {}
    for m in PAIR_LIST_CONST.finditer(text):
        attrs, name, list_body = m.groups()
        macos_only = re.search(r'#\[cfg\(\s*target_os\s*=\s*"macos"\s*\)\]', attrs)
        if not macos_only:
            consts.setdefault(name, []).append(list_body)
    for name in sorted(set(re.findall(r"\b([A-Z][A-Z0-9_]+)\b", body)) & set(consts)):
        variants = {tuple(PAIR.findall(strip_line_comments(b))) for b in consts[name]}
        if len(variants) != 1:
            raise SourceLayoutError(f"{at}: `{name}` has several non-macOS definitions; cannot tell which one ships.")
        out.extend(variants.pop())
    return out


def shortcuts():
    """command -> [keys] from the default key bindings."""
    out = {}
    for key, cmd in default_bindings(sources()):
        key = "+".join(part if len(part) <= 3 and part[0] == "F" else part.title() for part in key.split("+"))
        out.setdefault(cmd, []).append(key)
    return out


def front_matter(path):
    """(fields, body) of a page source; missing file -> ({}, "")."""
    if not os.path.exists(path):
        return {}, ""
    text = read(path)
    fields = {}
    if text.startswith("---\n"):
        end = text.index("\n---", 4)
        for line in text[4:end].splitlines():
            if ":" in line:
                key, value = line.split(":", 1)
                fields[key.strip()] = value.strip()
        text = text[end + 4 :].lstrip("\n")
    return fields, text


def version():
    m = re.search(r'^version\s*=\s*"([^"]+)"', read(os.path.join(ROOT, "Cargo.toml")), re.M)
    return m.group(1) if m else "unknown"


def main(out):
    names, sysvars, icon_ids, icon_alias = registry()
    alias_of = aliases()
    alias_target = {a: c for c, al in alias_of.items() for a in al}
    keys = shortcuts()
    since_path = os.path.join(WIKI, "since.json")
    since = json.loads(read(since_path)) if os.path.exists(since_path) else {}
    # A release run records new names under the version being released; a
    # hand run between releases marks them as coming in the next one.
    current = os.environ.get("WIKI_NEW_SINCE") or version()
    used_icons = set()

    def icon(name):
        seen = set()
        while name and name not in seen:
            seen.add(name)
            if name in icon_ids:
                return icon_ids[name]
            name = icon_alias.get(name) or (name[1:] if name.startswith("-") else None)
        return None

    def img(path, size=20):
        used_icons.add(path)
        return f'<img src="images/icons/{path}" width="{size}" alt="">'

    def page_of(name):
        name = name.lstrip("-").split("_")[0] if "_" in name else name.lstrip("-")
        if name in sysvars:
            return f"{name}-System-Variable"
        return f"{name}-Command"

    def link(name):
        return f"[`{name}`]({page_of(name)})"

    def first_release(name):
        if name not in since and current != "next release":
            since[name] = current
        return since.get(name, current)

    commands = {}
    for name in names:
        if "_" in name or name in sysvars:
            continue
        base = name.lstrip("-")
        commands.setdefault(base, set()).add(name)

    # Command pages.
    index = {}
    for base in sorted(commands):
        forms = sorted(commands[base], key=lambda n: (n.startswith("-"), n))
        fields, body = front_matter(os.path.join(WIKI, "commands", f"{base}.md"))
        target = alias_target.get(base)
        if target and target != base and not fields:
            fields = {"summary": f"Same as {link(target)}."}
        summary = fields.get("summary", "")
        index[base] = summary
        ic = icon(base)
        lines = [f"# {base} (Command)", ""]
        if ic:
            lines += [img(ic, 32), ""]
        if summary:
            lines += [summary, ""]
        facts = [("Command", " · ".join(f"`{f}`" for f in forms))]
        al = sorted(set(alias_of.get(base, [])) - {base})
        if al:
            facts.append(("Aliases", " · ".join(f"`{a}`" for a in al)))
        if keys.get(base):
            facts.append(("Shortcut", " · ".join(keys[base])))
        if fields.get("ribbon"):
            facts.append(("Ribbon", fields["ribbon"]))
        facts.append(("Since", first_release(base)))
        lines += ["| | |", "|---|---|"] + [f"| **{k}** | {v} |" for k, v in facts] + [""]
        if body:
            lines += [body.rstrip(), ""]
        if fields.get("related"):
            related = [r.strip() for r in fields["related"].split(",") if r.strip()]
            lines += ["## Related", "", " · ".join(link(r) for r in related), ""]
        lines += ["---", "[Command Reference](Command-Reference) · [System Variables](System-Variables)"]
        write(out, f"{base}-Command.md", "\n".join(lines) + "\n")

    # System variable pages.
    sv_index = {}
    for name in sorted(sysvars):
        fields, body = front_matter(os.path.join(WIKI, "sysvars", f"{name}.md"))
        summary = fields.get("summary", "")
        sv_index[name] = (fields, summary)
        lines = [f"# {name} (System Variable)", ""]
        if summary:
            lines += [summary, ""]
        facts = [
            ("Type", fields.get("type", "—")),
            ("Saved in", fields.get("saved", "—")),
            ("Default", fields.get("default", "—")),
            ("Since", first_release(name)),
        ]
        lines += ["| | |", "|---|---|"] + [f"| **{k}** | {v} |" for k, v in facts] + [""]
        if body:
            lines += [body.rstrip(), ""]
        if fields.get("related"):
            related = [r.strip() for r in fields["related"].split(",") if r.strip()]
            lines += ["## Related", "", " · ".join(link(r) for r in related), ""]
        lines += ["---", "[System Variables](System-Variables) · [Command Reference](Command-Reference)"]
        write(out, f"{name}-System-Variable.md", "\n".join(lines) + "\n")

    # Indexes.
    letters = sorted({b[0] for b in index})
    lines = [
        "# Command Reference",
        "",
        "Every command, in alphabetical order. Each name opens the command's own page; "
        "**F1** inside a running command opens the same page. A command that starts with `-` "
        "is the command-line form of a dialog command and is described on the command's page.",
        "",
        "Aliases are the short names from the default alias file; see "
        "[Customization](Customization#command-aliases) to change them. Type an apostrophe "
        "before a command to run it inside another one, for example `'ZOOM`.",
        "",
        "Jump to: " + " · ".join(f"[{c}](#{c.lower()})" for c in letters),
    ]
    current_letter = None
    for base in sorted(index):
        if base[0] != current_letter:
            current_letter = base[0]
            lines += ["", f"## {current_letter}", "", "| | Command | Aliases | What it does |", "|---|---|---|---|"]
        ic = icon(base)
        al = ", ".join(f"`{a}`" for a in sorted(set(alias_of.get(base, [])) - {base})) or "—"
        lines.append(f"| {img(ic) if ic else ''} | {link(base)} | {al} | {index[base] or '—'} |")
    write(out, "Command-Reference.md", "\n".join(lines) + "\n")

    lines = [
        "# System Variables",
        "",
        "System variables hold settings for the drawing and for the program. Type a variable's "
        "name at the command line to see its value and enter a new one, or use `SETVAR`. "
        "Each name opens the variable's own page.",
        "",
        "| Variable | Default | What it controls |",
        "|---|---|---|",
    ]
    for name in sorted(sv_index):
        fields, summary = sv_index[name]
        lines.append(f"| {link(name)} | {fields.get('default', '—')} | {summary or '—'} |")
    write(out, "System-Variables.md", "\n".join(lines) + "\n")

    # What's new: every release's summary, newest first, from changelogs/.
    notes = []
    folder = os.path.join(ROOT, "changelogs")
    for name in os.listdir(folder):
        m = re.match(r"v([\d.]+)\.md$", name)
        if not m:
            continue
        text = read(os.path.join(folder, name))
        title = re.search(r"^# .*?\(([^)]+)\)", text, re.M)
        summary = re.search(r"^> \*\*Summary:\*\*\s*(.+)$", text, re.M)
        notes.append((tuple(int(p) for p in m.group(1).split(".")), m.group(1), title.group(1) if title else "", summary.group(1).strip() if summary else ""))
    lines = [
        "# What's New",
        "",
        "Each release in short, newest first. The full notes, with every change and its contributors, "
        "are in the linked release notes; `CHANGELOG` opens the releases page.",
    ]
    for _, ver, date, summary in sorted(notes, reverse=True):
        url = f"https://github.com/HakanSeven12/OpenCADStudio/blob/main/changelogs/v{ver}.md"
        lines += ["", f"## {ver}" + (f" ({date})" if date else ""), "", summary or "—", "", f"[Release notes]({url})"]
    write(out, "Whats-New.md", "\n".join(lines) + "\n")

    # Hand-written pages and images.
    for name in os.listdir(os.path.join(WIKI, "pages")):
        text = read(os.path.join(WIKI, "pages", name))
        used_icons.update(re.findall(r'src="images/icons/([^"]+)"', text))
        write(out, name, text)
    images = os.path.join(WIKI, "images")
    for base, _, files in os.walk(images):
        for name in files:
            src = os.path.join(base, name)
            dst = os.path.join(out, "images", os.path.relpath(src, images))
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            shutil.copyfile(src, dst)
    for path in sorted(used_icons):
        src = os.path.join(ICONS, path)
        if not os.path.exists(src):
            # A page names an icon that has since been removed from
            # assets/icons. Say so and carry on: any copy already in the
            # wiki stays where it is.
            print(f"warning: a wiki page names a missing icon: {path}", file=sys.stderr)
            continue
        dst = os.path.join(out, "images", "icons", path)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(src, dst)
    shutil.copyfile(os.path.join(ROOT, "assets", "logo.svg"), os.path.join(out, "images", "logo.svg"))

    fix_links(out)
    with open(since_path, "w", encoding="utf-8") as f:
        json.dump(dict(sorted(since.items())), f, indent=0)
        f.write("\n")
    print(f"{len(index)} commands, {len(sv_index)} system variables, {len(used_icons)} icons")


def write(out, name, text):
    with open(os.path.join(out, name), "w", encoding="utf-8") as f:
        f.write(text)


def fix_links(out):
    """Point `NAME-Command` / `NAME-System-Variable` links at the page that
    exists (a name can be a system variable, a command or neither); a link to
    neither becomes plain code text."""
    pages = {os.path.splitext(n)[0] for n in os.listdir(out) if n.endswith(".md")}

    def repl(m):
        label, name = m.group(1), m.group(2)
        for page in (f"{name}-Command", f"{name}-System-Variable"):
            if page in pages:
                return f"[{label}]({page}{m.group(4) or ''})"
        return label

    pattern = re.compile(r"\[([^\]]+)\]\(([A-Z0-9_-]+?)-(Command|System-Variable)(#[^)]*)?\)")
    for name in pages:
        path = os.path.join(out, f"{name}.md")
        text = read(path)
        fixed = pattern.sub(repl, text)
        if fixed != text:
            write(out, f"{name}.md", fixed)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
