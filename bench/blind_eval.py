"""Evaluates the blind-test output: checker problems and token counts.

Usage: python blind_eval.py   (set TIKTOKEN_CACHE_DIR to bench/.tiktoken-cache)
"""
import glob, json, os, subprocess, sys
import tiktoken

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
CHECK = os.path.join(ROOT, 'proto', 'xcheck.py')
ENC = {n: tiktoken.get_encoding(n) for n in ['o200k_base', 'cl100k_base']}

def tokens(paths):
    text = '\n'.join(open(p, encoding='utf-8').read() for p in paths)
    return {n: len(e.encode(text)) for n, e in ENC.items()}, text.count('\n') + 1

def check(app):
    r = subprocess.run([sys.executable, CHECK, app, '--json'], capture_output=True, text=True, encoding='utf-8')
    try:
        return json.loads(r.stdout)
    except json.JSONDecodeError:
        return [{'file': '?', 'line': 0, 'code': 'CRASH', 'message': (r.stderr or r.stdout)[-600:], 'hint': None}]

def main():
    results = json.load(open(os.path.join(HERE, 'results.json'), encoding='utf-8'))
    s5 = next(s for s in results['slices'] if s['id'] == 'S5')
    for app in sorted(glob.glob(os.path.join(ROOT, 'blind-test', '*'))):
        name = os.path.basename(app)
        files = sorted(glob.glob(os.path.join(app, 'src', '*.x')))
        own = [f for f in files if os.path.basename(f) not in ('externs.x',) and not (name == 'trendify-comments' and os.path.basename(f) == 'app.x')]
        t, lines = tokens(own) if own else ({'o200k_base': 0, 'cl100k_base': 0}, 0)
        print(f'== {name}: {len(own)} file(s) written, {lines} lines, {t["o200k_base"]:,} tokens (o200k), {t["cl100k_base"]:,} (cl100k)')
        if name == 'trendify-comments' and own:
            hand, hl = tokens([os.path.join(ROOT, 'samples', 'trendify', 'src', 'comments.x')])
            print(f'   hand-written comments.x: {hl} lines, {hand["o200k_base"]:,} tokens; blind/hand = {t["o200k_base"] / hand["o200k_base"]:.2f}')
            print(f'   original (Laravel + Flutter): {s5["baseline_o200k_base"]:,} tokens; original/blind = '
                  f'{s5["baseline_o200k_base"] / t["o200k_base"]:.2f}x (cl100k {s5["baseline_cl100k_base"] / t["cl100k_base"]:.2f}x)')
        items = check(app)
        errors = [i for i in items if not i['code'].startswith('W')]
        print(f'   checker: {len(errors)} error(s), {len(items) - len(errors)} warning(s)')
        for i in items:
            hint = f" ({i['hint']})" if i['hint'] else ''
            print(f"   {i['file']}:{i['line']}: {i['code']} {i['message']}{hint}")

if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    main()
