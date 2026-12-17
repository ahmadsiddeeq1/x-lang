"""Plants one typical mistake at a time in a copy of a sample app and checks that xcheck reports it.

Usage: python mutations.py [--x]   (run from anywhere; exits 1 if a mistake goes unreported)
  --x  check with the Rust tool (x/target/release/x check --json) instead of proto/xcheck.py
"""
import json, os, shutil, subprocess, sys, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
CHECK = os.path.join(ROOT, 'proto', 'xcheck.py')
X = os.path.join(ROOT, 'x', 'target', 'release', 'x.exe' if os.name == 'nt' else 'x')
USE_X = '--x' in sys.argv
APPS = {'quiz': os.path.join(ROOT, 'samples', 'quiz'), 'trendify': os.path.join(ROOT, 'samples', 'trendify')}

# (app, file, old text, new text, codes that count as caught, what the mistake is)
M = [
    ('trendify', 'comments.x', 'status == visible or me and status == held', 'status == visibel or me and status == held', {'E205'}, 'enum value misspelled'),
    ('trendify', 'comments.x', 'q = visible_comments(v).where', 'q = visible_comment(v).where', {'E206'}, 'function name misspelled'),
    ('trendify', 'comments.x', 'Comment.create(video: v,', 'Comment.create(vidoe: v,', {'E203'}, 'field misspelled in create'),
    ('trendify', 'comments.x', 'parent?.inc(replies_count)', 'parent?.inc(reply_count)', {'E203'}, 'field misspelled in inc'),
    ('trendify', 'comments.x', 'c.thunders_count += was ? -1 : 1', 'c.thunder_count += was ? -1 : 1', {'E203'}, 'app row field misspelled'),
    ('trendify', 'comments.x', 'r = get comments/{c.id}/replies(', 'r = get comment/{c.id}/replies(', {'E301'}, 'endpoint path wrong in the app'),
    ('trendify', 'comments.x', 'get videos/:id/comments(sort top|newest = top) public', 'get videos/:id/comments(order top|newest = top) public', {'E302', 'E206'}, 'endpoint param renamed, app not updated'),
    ('trendify', 'comments.x', 'segmented sort top "Top" newest "Newest"', 'segmented sort top "Top" latest "Newest"', {'E205'}, 'segmented value not in the state type'),
    ('trendify', 'comments.x', '-> start_reply(c)', '-> startreply(c)', {'E206'}, 'action name misspelled'),
    ('trendify', 'comments.x', 'icon_button send_rounded brand if not sending', 'icon_button send_rounded brnad if not sending', {'E311'}, 'theme color misspelled'),
    ('trendify', 'comments.x', '    sending = true\n', '    sendng = true\n', {'W601'}, 'state misspelled in an assignment'),
    ('trendify', 'comments.x', 'reply_to_user_id text 26..26?) rate comments', 'reply_to_user_id text 26..26?) rate comment', {'E305'}, 'rate name misspelled'),
    ('trendify', 'comments.x', 'p.loaded.add(c)', 'p.loadd.add(c)', {'E203'}, 'client field misspelled'),
    ('trendify', 'comments.x', 'draft.clear', 'draft.clean', {'E203'}, 'editor method misspelled'),
    ('trendify', 'comments.x', 'out id video_id parent_id body', 'out id video_id parent_id bdy', {'E206', 'E203'}, 'out field misspelled'),
    ('trendify', 'comments.x', '    row gap 10 pad(', '    rwo gap 10 pad(', {'E310'}, 'element misspelled'),
    ('trendify', 'comments.x', '  state sending = false', '   state sending = false', {'E101'}, 'odd indentation'),
    ('trendify', 'comments.x', 'check c.video.user == me else fail', 'check c.video.user == me fail', {'E104'}, 'check without else'),
    ('trendify', 'comments.x', 'comments.items.find(id == c.parent_id)', 'comments.items.find(id == c.parent)', {'E203'}, 'model field the app cannot see (not in out)'),
    ('trendify', 'comments.x', 'Tile(r, reply: true)', 'Tile(r, replying: true)', {'E208'}, 'component param misspelled'),
    ('trendify', 'comments.x', 'fn toggle_pin(c Comment)', 'fn toggle_pin(c Coment)', {'E201'}, 'type misspelled'),
    ('trendify', 'comments.x', 'comments.insert_first(c)', 'comments.prepend(c)', {'E203'}, 'paged source method that does not exist'),
    ('trendify', 'comments.x', 'thundered: me in thunderers', 'thundered: me in thunderer', {'E206'}, 'relation misspelled in out'),
    ('quiz', 'accounts.x', 'is_admin = role == admin', 'is_admin = role == admn', {'E205'}, 'enum value misspelled'),
    ('quiz', 'practice.x', 'queue grade_session(s)', 'queue grade_sessions(s)', {'E502'}, 'queue of a job that does not exist'),
    ('quiz', 'practice.x', 'question_count int 1..config.max_questions', 'question_count int 1..config.max_question', {'E207'}, 'config key misspelled'),
    ('quiz', 'admin.x', '        name search sort "المادة"', '        nme search sort "المادة"', {'E206', 'E402', 'E203'}, 'admin column misspelled'),
    ('quiz', 'admin.x', 'filters stage is_active', 'filters stage active', {'E402'}, 'admin filter misspelled'),
    ('quiz', 'admin.x', 'stage preload reset branches', 'stage preload reset branchs', {'E402'}, 'admin reset field misspelled'),
    ('quiz', 'admin.x', 'role badge color(role == admin ? warning : gray)', 'role badge color(role == admin ? warn : gray)', {'E206'}, 'admin color misspelled'),
    ('quiz', 'catalog.x', 'chapters [Chapter] order sort_order, number, id', 'chapters [Chapter] order sort, number, id', {'E203'}, 'has-many order field misspelled'),
    ('quiz', 'accounts.x', 'stage Stage? "المرحلة"', 'stage Stag? "المرحلة"', {'E201'}, 'type misspelled'),
    ('quiz', 'accounts.x', 'sessions [PracticeSession]', 'sessions [PracticeAnswer]', {'E204'}, 'has-many without a back reference'),
    ('quiz', 'catalog.x', '    subject.out(full)', '    subject.out(ful)', {'E210'}, 'out shape misspelled'),
    ('quiz', 'catalog.x', '    check_subject(subject)\n    subject.out(full)', '    check_subject(subject, me)\n    subject.out(full)', {'E208'}, 'too many arguments'),
    ('quiz', 'practice.x', '.filter(subject_id, status, mode)', '.filter(subject_id, statuss, mode)', {'E206'}, 'filter param misspelled'),
    ('quiz', 'accounts.x', 'password text ..255, device_name text ..100?) public rate auth', 'password text ..255, device_name text ..100?) public rate auht', {'E305'}, 'rate name misspelled'),
    ('quiz', 'app.x', 'targets api admin', 'targets api admn', {'E105'}, 'target misspelled'),
    ('quiz', 'catalog.x', '.order(year desc nulls last, chapter, id)', '.order(year desc nulls last, chaptr, id)', {'E206'}, 'order field misspelled'),
    ('quiz', 'catalog.x', '  get questions/:question\n', '  get questions/:qestion\n', {'E206'}, 'path param misspelled'),
    ('quiz', 'accounts.x', 'stage{id name} branch{id name}', 'stage{id nam} branch{id name}', {'E206', 'E203'}, 'picked field misspelled'),
    ('quiz', 'catalog.x', '  get stages public', '  get stages publik', {'E104'}, 'endpoint flag misspelled'),
    ('quiz', 'catalog.x', 'rows.sum(count)', 'rows.sum(cnt)', {'E206'}, 'grouped row key misspelled'),
    ('quiz', 'accounts.x', 'fn unlimited(u User, f AiFeature) = u.is_admin or', 'fn unlimited(u User, f AiFeature) = u.is_admn or', {'E203'}, 'model field misspelled'),
    ('quiz', 'accounts.x', 'phone phone mobile unique(User)', 'phone phone mobile unique(Users)', {'E201'}, 'unique rule model misspelled'),
    ('quiz', 'accounts.x', 'different(current_password)', 'different(current_pasword)', {'E206'}, 'different() param misspelled'),
]

def run(app_dir):
    cmd = [X, 'check', app_dir, '--json'] if USE_X else [sys.executable, CHECK, app_dir, '--json']
    r = subprocess.run(cmd, capture_output=True, text=True, encoding='utf-8')
    try:
        return json.loads(r.stdout)
    except json.JSONDecodeError:
        return [{'file': '?', 'line': 0, 'code': 'CRASH', 'message': (r.stderr or r.stdout)[-400:], 'hint': None}]

def main():
    caught, rows = 0, []
    for app, file, old, new, codes, what in M:
        tmp = tempfile.mkdtemp(prefix='xmut-')
        try:
            dst = os.path.join(tmp, app)
            shutil.copytree(APPS[app], dst)
            path = os.path.join(dst, 'src', file)
            src = open(path, encoding='utf-8').read()
            n = src.count(old)
            if n != 1:
                rows.append(('SETUP', what, f'old text found {n} times in {file}'))
                continue
            open(path, 'w', encoding='utf-8', newline='\n').write(src.replace(old, new))
            items = run(dst)
            got = [i for i in items if i['code'] in codes]
            crash = [i for i in items if i['code'] in ('CRASH', 'E000')]
            if crash:
                rows.append(('CRASH', what, crash[0]['message']))
            elif got:
                caught += 1
                i = got[0]
                hint = f" ({i['hint']})" if i['hint'] else ''
                rows.append(('ok', what, f"{i['file']}:{i['line']}: {i['code']} {i['message']}{hint}"))
            else:
                other = '; '.join(f"{i['code']} {i['message']}" for i in items[:2]) or 'nothing reported'
                rows.append(('MISSED', what, other))
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
    for status, what, detail in rows:
        print(f'{status:6} {what:45} {detail}')
    print(f'\ncaught {caught} of {len(M)}')
    return 0 if caught == len(M) else 1

if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    sys.exit(main())
