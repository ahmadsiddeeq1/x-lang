"""Whole-run token use of the blind X runs and the Laravel + Flutter control runs.

Reads Claude Code's agent transcripts. A reply is stored as several lines with the
same message id, so each API call is counted once. The figure the agent tool shows
when a run ends is the last call's context, not the run's total: the totals here
add up every call.

Cost is in input-token units, with Anthropic's price ratios: uncached input 1,
cache write 1.25 (5 minutes) or 2 (1 hour), cache read 0.1, output 5.

    python bench/session_usage.py            # writes bench/session_results.md and .json
    python bench/session_usage.py --calls    # also prints every call
"""
import json
import os
import sys
from datetime import datetime

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
TRANSCRIPTS = os.path.expanduser('~/.claude/projects/C--Users-a-Music')
W = {'in': 1.0, 'cw5': 1.25, 'cw1h': 2.0, 'cr': 0.1, 'out': 5.0}


def load_runs():
    with open(os.path.join(HERE, 'runs.json'), encoding='utf-8') as f:
        return json.load(f)


def ts(s):
    return datetime.fromisoformat(s.replace('Z', '+00:00'))


def run_usage(path, pause_after_s=1800):
    calls, order, tool_ids = {}, [], set()
    stamps = []
    with open(path, encoding='utf-8') as f:
        for line in f:
            try:
                o = json.loads(line)
            except ValueError:
                continue
            if o.get('timestamp'):
                stamps.append(ts(o['timestamp']))
            if o.get('type') != 'assistant':
                continue
            m = o.get('message') or {}
            if m.get('model') == '<synthetic>':
                continue
            mid = m.get('id') or o.get('requestId')
            u = m.get('usage') or {}
            if mid not in calls:
                order.append(mid)
                calls[mid] = {'usage': u, 'time': ts(o['timestamp']), 'tools': 0}
            elif (u.get('output_tokens') or 0) > (calls[mid]['usage'].get('output_tokens') or 0):
                calls[mid]['usage'] = u
            for b in m.get('content') or []:
                # The final hand-back of the report isn't work, so it isn't counted as a tool call.
                if (isinstance(b, dict) and b.get('type') == 'tool_use' and b.get('id') not in tool_ids
                        and b.get('name') != 'SubagentHandback'):
                    tool_ids.add(b.get('id'))
                    calls[mid]['tools'] += 1

    rows, t = [], {k: 0 for k in ('in', 'cw5', 'cw1h', 'cr', 'out', 'think')}
    for mid in order:
        u = calls[mid]['usage']
        cc = u.get('cache_creation') or {}
        cw = u.get('cache_creation_input_tokens') or 0
        cw1h = cc.get('ephemeral_1h_input_tokens') or 0
        r = {
            'in': u.get('input_tokens') or 0,
            'cw5': cc.get('ephemeral_5m_input_tokens', cw - cw1h) or 0,
            'cw1h': cw1h,
            'cr': u.get('cache_read_input_tokens') or 0,
            'out': u.get('output_tokens') or 0,
            'think': (u.get('output_tokens_details') or {}).get('thinking_tokens') or 0,
            'tools': calls[mid]['tools'],
            'time': calls[mid]['time'].isoformat(),
        }
        r['context'] = r['in'] + r['cw5'] + r['cw1h'] + r['cr'] + r['out']
        rows.append(r)
        for k in t:
            t[k] += r[k]

    # Pauses (a usage limit) count as idle: wall time minus gaps longer than pause_after_s.
    stamps.sort()
    active = sum((b - a).total_seconds() for a, b in zip(stamps, stamps[1:]) if (b - a).total_seconds() <= pause_after_s)
    paused = sum((b - a).total_seconds() for a, b in zip(stamps, stamps[1:]) if (b - a).total_seconds() > pause_after_s)
    cost = sum(t[k] * W[k] for k in W)
    return {
        'calls': len(rows),
        'tool_calls': len(tool_ids),
        **t,
        'cache_write': t['cw5'] + t['cw1h'],
        'processed': t['in'] + t['cw5'] + t['cw1h'] + t['cr'] + t['out'],
        'cost': round(cost),
        'cost_output_share': round(t['out'] * W['out'] / cost, 3) if cost else 0,
        'final_context': rows[-1]['context'] if rows else 0,
        'active_minutes': round(active / 60, 1),
        'paused_minutes': round(paused / 60, 1),
        'per_call': rows,
    }


def code_tokens(files):
    import tiktoken
    enc = {n: tiktoken.get_encoding(n) for n in ('o200k_base', 'cl100k_base')}
    out = {'files': len(files), 'lines': 0, 'o200k_base': 0, 'cl100k_base': 0}
    for p in files:
        with open(p, encoding='utf-8') as f:
            s = f.read()
        out['lines'] += s.count('\n') + (0 if s.endswith('\n') or not s else 1)
        for n, e in enc.items():
            out[n] += len(e.encode(s, disallowed_special=()))
    return out


def written_files(run):
    base = os.path.join(ROOT, run['dir'])
    skip = set(run.get('skip', []))
    found = []
    for d, _, names in os.walk(base):
        rel_d = os.path.relpath(d, base).replace('\\', '/')
        if any(rel_d == s or rel_d.startswith(s + '/') for s in skip):
            continue
        for n in names:
            rel = (n if rel_d == '.' else f'{rel_d}/{n}')
            if rel not in skip:
                found.append(os.path.join(d, n))
    return sorted(found)


def fmt(n):
    return f'{n:,}'


def main():
    show_calls = '--calls' in sys.argv
    runs = load_runs()
    results = []
    for run in runs:
        path = os.path.join(TRANSCRIPTS, run['transcript'])
        u = run_usage(path)
        counted = run.get('counted', True)
        # An attempt that isn't counted wrote nothing; its folder now holds the rerun's files.
        files = written_files(run) if counted else []
        c = code_tokens(files)
        results.append({**{k: run[k] for k in ('task', 'side', 'label')}, 'counted': counted, 'usage': u, 'code': c,
                        'files_written': [os.path.relpath(p, ROOT).replace('\\', '/') for p in files],
                        'note': run.get('note', '')})
        if show_calls:
            print(f"== {run['label']}")
            for r in u['per_call']:
                print(f"  {r['time'][11:19]} in {r['in']:>3} cw {r['cw5'] + r['cw1h']:>7,} cr {r['cr']:>7,} out {r['out']:>7,} (thinking {r['think']:>7,}) tools {r['tools']}")

    lines = ['# Whole-run token use: X against Laravel + Flutter', '',
             'Every API call of each agent run, added up (`bench/session_usage.py`). Cost is in input-token units: '
             'uncached input 1, cache write 1.25 (2 for 1-hour writes), cache read 0.1, output 5.', '',
             '| Run | Calls | Tools | Cache writes | Cache reads | Output | of it thinking | Cost | Final context | Code written (o200k) |',
             '|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|']
    for r in results:
        u, c = r['usage'], r['code']
        label = r['label'] if r['counted'] else f"{r['label']}, not counted"
        lines.append(f"| {label} | {u['calls']} | {u['tool_calls']} | {fmt(u['cache_write'])} | {fmt(u['cr'])} | "
                     f"{fmt(u['out'])} | {fmt(u['think'])} | {fmt(u['cost'])} | {fmt(u['final_context'])} | {fmt(c['o200k_base'])} |")
    lines += ['', '| Task | X cost | Laravel + Flutter cost | Ratio | X output | L+F output | Ratio | X code | L+F code | Ratio |',
              '|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|']
    tasks = []
    for r in results:
        if r['task'] not in tasks:
            tasks.append(r['task'])
    tot = {'x': {'cost': 0, 'out': 0, 'code': 0}, 'lf': {'cost': 0, 'out': 0, 'code': 0}}
    summary = []
    for task in tasks:
        x = next((r for r in results if r['task'] == task and r['side'] == 'X' and r['counted']), None)
        lf = next((r for r in results if r['task'] == task and r['side'] != 'X' and r['counted']), None)
        if not x or not lf:
            continue
        row = {'task': task}
        for key, xv, lv in (('cost', x['usage']['cost'], lf['usage']['cost']),
                            ('out', x['usage']['out'], lf['usage']['out']),
                            ('code', x['code']['o200k_base'], lf['code']['o200k_base'])):
            row[key] = {'x': xv, 'lf': lv, 'ratio': round(lv / xv, 2) if xv else None}
            tot['x'][key] += xv
            tot['lf'][key] += lv
        summary.append(row)
        lines.append(f"| {task} | {fmt(row['cost']['x'])} | {fmt(row['cost']['lf'])} | {row['cost']['ratio']}× | "
                     f"{fmt(row['out']['x'])} | {fmt(row['out']['lf'])} | {row['out']['ratio']}× | "
                     f"{fmt(row['code']['x'])} | {fmt(row['code']['lf'])} | {row['code']['ratio']}× |")
    if len(summary) > 1:
        t = {k: round(tot['lf'][k] / tot['x'][k], 2) for k in ('cost', 'out', 'code')}
        lines.append(f"| **Both** | **{fmt(tot['x']['cost'])}** | **{fmt(tot['lf']['cost'])}** | **{t['cost']}×** | "
                     f"**{fmt(tot['x']['out'])}** | **{fmt(tot['lf']['out'])}** | **{t['out']}×** | "
                     f"**{fmt(tot['x']['code'])}** | **{fmt(tot['lf']['code'])}** | **{t['code']}×** |")
    notes = [f"- {r['label']}: {r['note']}" for r in results if r['note']]
    if notes:
        lines += ['', 'Notes:'] + notes
    with open(os.path.join(HERE, 'session_results.md'), 'w', encoding='utf-8') as f:
        f.write('\n'.join(lines) + '\n')
    with open(os.path.join(HERE, 'session_results.json'), 'w', encoding='utf-8') as f:
        json.dump({'weights': W, 'runs': results, 'summary': summary, 'totals': tot}, f, indent=1, ensure_ascii=False)
    print('\n'.join(lines))


if __name__ == '__main__':
    main()
