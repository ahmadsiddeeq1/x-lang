"""Counts tokens for the Phase 0 benchmark: the Laravel/Flutter originals against the X samples.

Usage: python count_tokens.py   (needs tiktoken; set TIKTOKEN_CACHE_DIR to bench/.tiktoken-cache)
Writes results.md and results.json next to this script.

Two counts per file:
  raw       the file as an AI reads it (comments, blank lines, imports included)
  stripped  without full-line comments and blank lines (strings, heredocs and prompts kept)
"""
import json, os, re, sys
import tiktoken

HERE = os.path.dirname(os.path.abspath(__file__))
ENCODINGS = ['o200k_base', 'cl100k_base']
ENC = {name: tiktoken.get_encoding(name) for name in ENCODINGS}

def resolve(path, roots):
    root, rest = path.split('/', 1)
    return os.path.join(roots[root], rest) if root in roots else path

def pick_lines(text, spec):
    if not spec:
        return text
    lines = text.split('\n')
    keep = []
    for part in spec.split(','):
        a, _, b = part.partition('-')
        a, b = int(a), int(b or a)
        keep.extend(lines[a - 1:b])
    return '\n'.join(keep)

def lang_of(path):
    return {'.php': 'php', '.dart': 'dart', '.x': 'x'}.get(os.path.splitext(path)[1], 'text')

def strip(text, lang):
    """Drop full-line comments and blank lines; keep everything inside strings."""
    out, block, heredoc, triple = [], False, None, None
    for line in text.split('\n'):
        s = line.strip()
        if heredoc:
            out.append(line)
            if re.match(re.escape(heredoc) + r'\b', s):
                heredoc = None
            continue
        if triple:
            out.append(line)
            if line.count(triple) % 2 == 1:
                triple = None
            continue
        if block:
            if '*/' in s:
                block = False
            continue
        if not s:
            continue
        if lang in ('php', 'dart'):
            if s.startswith('//') or (lang == 'php' and s.startswith('#') and not s.startswith('#[')):
                continue
            if s.startswith('/*'):
                if '*/' not in s[2:]:
                    block = True
                continue
        if lang == 'x' and (s == '#' or s.startswith('# ')):
            continue
        out.append(line)
        if lang == 'php':
            m = re.search(r"<<<'?([A-Za-z_]+)'?\s*$", line)
            if m:
                heredoc = m.group(1)
        if lang in ('dart', 'x'):
            for q in ('"""', "'''"):
                if line.count(q) % 2 == 1:
                    triple = q
                    break
    return '\n'.join(out)

def measure(entry, roots):
    path = resolve(entry['path'], roots)
    text = open(path, encoding='utf-8').read().replace('\r\n', '\n')
    text = pick_lines(text, entry.get('lines'))
    lang = lang_of(path)
    stripped = strip(text, lang)
    row = {'path': entry['path'], 'lines_spec': entry.get('lines'), 'part': entry.get('part'), 'note': entry.get('note'),
           'lines': text.count('\n') + 1, 'chars': len(text)}
    for name, enc in ENC.items():
        row[name] = len(enc.encode(text))
        row[name + '_stripped'] = len(enc.encode(stripped))
    return row

def total(rows, key):
    return sum(r[key] for r in rows)

def ratio(a, b):
    return round(a / b, 2) if b else None

def main():
    m = json.load(open(os.path.join(HERE, 'manifest.json'), encoding='utf-8'))
    roots = m['roots']
    keys = ENCODINGS + [e + '_stripped' for e in ENCODINGS]
    result = {'encodings': ENCODINGS, 'slices': [], 'totals': {}, 'x_support': [], 'spec': {}}
    all_b, all_x = [], []
    for sl in m['slices']:
        b = [measure(e, roots) for e in sl['baseline']]
        x = [measure(e, roots) for e in sl['x']]
        all_b += b
        all_x += x
        entry = {'id': sl['id'], 'name': sl['name'], 'baseline_files': b, 'x_files': x}
        for k in keys + ['lines', 'chars']:
            entry['baseline_' + k] = total(b, k)
            entry['x_' + k] = total(x, k)
            entry['ratio_' + k] = ratio(entry['baseline_' + k], entry['x_' + k])
        parts = sorted({r['part'] for r in b if r['part']})
        if parts:
            entry['parts'] = {}
            for p in parts:
                bp = [r for r in b if r['part'] == p]
                xp = [r for r in x if r['part'] == p]
                entry['parts'][p] = {k: {'baseline': total(bp, k), 'x': total(xp, k), 'ratio': ratio(total(bp, k), total(xp, k))}
                                     for k in keys}
        result['slices'].append(entry)
    for k in keys + ['lines', 'chars']:
        result['totals']['baseline_' + k] = total(all_b, k)
        result['totals']['x_' + k] = total(all_x, k)
        result['totals']['ratio_' + k] = ratio(total(all_b, k), total(all_x, k))
    sup = [measure(e, roots) for e in m['x_support']]
    result['x_support'] = sup
    for k in keys:
        result['totals']['x_with_support_' + k] = total(all_x, k) + total(sup, k)
        result['totals']['ratio_with_support_' + k] = ratio(total(all_b, k), total(all_x, k) + total(sup, k))
    spec = open(m['spec'], encoding='utf-8').read()
    result['spec'] = {'path': m['spec'], 'lines': spec.count('\n') + 1, 'chars': len(spec),
                      **{name: len(enc.encode(spec)) for name, enc in ENC.items()}}
    json.dump(result, open(os.path.join(HERE, 'results.json'), 'w', encoding='utf-8'), ensure_ascii=False, indent=1)
    md = render(result)
    open(os.path.join(HERE, 'results.md'), 'w', encoding='utf-8', newline='\n').write(md)
    print(md)

def render(r):
    t = r['totals']
    o, c = 'o200k_base', 'cl100k_base'
    out = ['# Phase 0 token counts', '',
           'Tokens counted with tiktoken (`o200k_base`, `cl100k_base`). Ratio = original tokens / X tokens.',
           '"Raw" is each file as an AI reads it. "Stripped" drops full-line comments and blank lines on both sides.', '',
           '| Slice | Original lines | X lines | Original tokens | X tokens | Ratio | Ratio (cl100k) | Ratio, stripped |',
           '|---|---:|---:|---:|---:|---:|---:|---:|']
    for s in r['slices']:
        out.append(f"| {s['id']} {s['name']} | {s['baseline_lines']:,} | {s['x_lines']:,} | {s['baseline_' + o]:,} | "
                   f"{s['x_' + o]:,} | {s['ratio_' + o]}× | {s['ratio_' + c]}× | {s['ratio_' + o + '_stripped']}× |")
    out.append(f"| **Total** | **{t['baseline_lines']:,}** | **{t['x_lines']:,}** | **{t['baseline_' + o]:,}** | "
               f"**{t['x_' + o]:,}** | **{t['ratio_' + o]}×** | **{t['ratio_' + c]}×** | **{t['ratio_' + o + '_stripped']}×** |")
    out += ['', f"With the X support files counted too (config and extern declarations, {sum(x[o] for x in r['x_support']):,} tokens): "
            f"**{t['ratio_with_support_' + o]}×** (o200k), {t['ratio_with_support_' + c]}× (cl100k).", '']
    for s in r['slices']:
        if s.get('parts'):
            out.append(f"{s['id']} by part (o200k raw): " + '; '.join(
                f"{p} {v[o]['baseline']:,} → {v[o]['x']:,} ({v[o]['ratio']}×)" for p, v in s['parts'].items()) + '.')
    sp = r['spec']
    out += ['', f"The spec (`docs/SPEC.md`, {sp['lines']} lines): **{sp[o]:,}** tokens (o200k), {sp[c]:,} (cl100k).", '',
            '## Files', '', '| Slice | File | Lines | Tokens (o200k) | Stripped |', '|---|---|---:|---:|---:|']
    for s in r['slices']:
        for f in s['baseline_files'] + s['x_files']:
            name = f['path'] + (f" (lines {f['lines_spec']})" if f['lines_spec'] else '')
            out.append(f"| {s['id']} | {name} | {f['lines']} | {f[o]:,} | {f[o + '_stripped']:,} |")
    for f in r['x_support']:
        out.append(f"| support | {f['path']} | {f['lines']} | {f[o]:,} | {f[o + '_stripped']:,} |")
    return '\n'.join(out) + '\n'

if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    main()
