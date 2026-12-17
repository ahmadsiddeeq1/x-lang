"""Checks that the AI prompts written in X render to the same text as the PHP originals.

Both sides are rendered with the same placeholders for the interpolated values and compared
character by character. Usage: python check_prompts.py
"""
import difflib, re, sys, textwrap

Q = r'C:\Users\a\Documents\mnt\i\dev\coding\web\backend\php\frameworks\laravel\projects\ai_quiz'
X = r'C:\Users\a\Music\x-lang\samples\quiz\src'

def read(path):
    return open(path, encoding='utf-8').read().replace('\r\n', '\n')

def php_literals(code):
    """Concatenate the PHP string literals in code, decoding escapes."""
    out = []
    for m in re.finditer(r'"((?:\\.|[^"\\])*)"|\'((?:\\.|[^\'\\])*)\'', code):
        if m.group(1) is not None:
            s = m.group(1)
            s = re.sub(r'\\(["\\$n])', lambda e: '\n' if e.group(1) == 'n' else e.group(1), s)
        else:
            s = re.sub(r"\\(['\\])", r'\1', m.group(2))
        out.append(s)
    return ''.join(out)

def x_block(src, start_pattern):
    """The text of the X triple-quoted string that starts on the line matching start_pattern."""
    lines = src.split('\n')
    i = next(k for k, l in enumerate(lines) if re.search(start_pattern, l))
    j = next(k for k in range(i + 1, len(lines)) if lines[k].strip() == '"""')
    return textwrap.dedent('\n'.join(lines[i + 1:j]))

def x_string(src, pattern):
    m = re.search(pattern, src)
    return m.group(1).replace('\\n', '\n')

def php_template(s):
    """PHP {$a->b->c} interpolation written as X {a.b.c}."""
    return re.sub(r'\{\$([a-z_]+(?:->[a-z_]+)*)\}', lambda m: '{' + m.group(1).replace('->', '.') + '}', s)

def compare(name, a, b):
    if a == b:
        print(f'same  {name} ({len(a)} characters)')
        return True
    print(f'DIFF  {name}')
    for line in difflib.unified_diff(a.split('\n'), b.split('\n'), 'php', 'x', lineterm=''):
        print('      ' + line)
    return False

def main():
    ok = True
    # 1. Explain prompt (QuestionExplainer::write vs catalog.x write_explanation)
    php = read(Q + r'\app\Services\Practice\QuestionExplainer.php')
    stmt = php[php.index('$prompt = '):]
    stmt = stmt[:stmt.index(';\n')]
    stmt = stmt.replace('($stage ? " ({$stage})" : \'\')', '"<STAGE>"').replace('.$details', '."<DETAILS>"')
    p = php_literals(stmt).replace('{$subject->name}', '<NAME>')
    xs = read(X + r'\catalog.x')
    x = x_block(xs, r'prompt = """$')
    x = x.replace('{stage ? " ({stage})" : ""}', '<STAGE>').replace('{q.subject.name}', '<NAME>').replace('{details}', '<DETAILS>')
    ok &= compare('explain prompt', p, x)

    # 2. Grading prompt (AnswerGrader::prompt heredoc vs practice.x grading_prompt)
    php = read(Q + r'\app\Services\Practice\AnswerGrader.php')
    body = php[php.index('<<<PROMPT\n') + len('<<<PROMPT\n'):php.index('\nPROMPT;')]
    for k, v in {'{$stage}': '<STAGE>', '{$subject}': '<SUBJECT>', '{$list}': '<LIST>', '{$images}': '<IMAGES>'}.items():
        body = body.replace(k, v)
    xs = read(X + r'\practice.x')
    block = x_block(xs, r'^  """$')
    for k, v in {'{s.subject.stage?.name ?? "السادس الإعدادي"}': '<STAGE>', '{s.subject.name}': '<SUBJECT>',
                 '{items}': '<LIST>', '{images}': '<IMAGES>'}.items():
        block = block.replace(k, v)
    ok &= compare('grading prompt', body, block)

    # 3. The parts of the grading prompt built in code
    stage_default = re.search(r"\?\? '([^']+)';", php).group(1)
    ok &= compare('grading: stage default', stage_default, re.search(r'stage\?\.name \?\? "([^"]+)"\}', xs).group(1))
    ok &= compare('grading: images text', php_literals(re.search(r'\? ("\\n\\n[^"]+")', php).group(1)),
                  x_string(xs, r'has_images \? "([^"]+)"'))
    item = php_template(re.search(r'return "(السؤال[^"]+)";', php).group(1)).replace('{typed}', '').replace('\\n', '\n')
    ok &= compare('grading: item text', item, x_string(xs, r'a => "(السؤال[^"]+)"'))
    typed = re.search(r'\? "(\\n---\\n\{\$a->answer_text\}\\n---)" : \'([^\']+)\'', php)
    ok &= compare('grading: typed answer', php_template(typed.group(1)).replace('\\n', '\n'),
                  x_string(xs, r'a\.answer_text \? "([^"]+)"'))
    ok &= compare('grading: no typed answer', typed.group(2), x_string(xs, r'---" : "([^"]+)"'))
    print('all prompts match' if ok else 'PROMPTS DIFFER')
    return 0 if ok else 1

if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    sys.exit(main())
