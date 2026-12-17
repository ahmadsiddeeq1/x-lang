enum PracticeMode
  practice "تدريب"
  exam "امتحان بوقت محدد"

enum PracticeStatus (color)
  in_progress "قيد الحل" gray
  grading "جاري التصحيح" warning
  graded "تم التصحيح" success
  grading_failed "فشل التصحيح" danger

enum PracticeSource
  ministerial "أسئلة وزارية"
  ai "أسئلة من الكتاب بالذكاء الاصطناعي"
  mixed "مختلطة"
  predictions "المرشحات"
  fn generates = self in [ai, mixed]

enum PracticeQuestionType
  written "مقالية"
  mcq "اختيار من متعدد وصح أو خطأ"
  mixed "مختلطة"

enum Verdict (color, points num)
  correct "صحيحة" success 1
  partial "صحيحة جزئياً" warning 0.5
  incorrect "خاطئة" danger 0
  unanswered "بدون إجابة" gray 0

model PracticeSession owner user
  user User
  subject Subject
  mode PracticeMode = practice
  source PracticeSource = mixed
  question_type PracticeQuestionType = mixed
  chapter_ids [int]?
  question_count int
  time_limit_minutes int?
  status PracticeStatus = in_progress
  started_at time?
  expires_at time?
  submitted_at time?
  graded_at time?
  score num?
  max_score num?
  percentage num?
  overall_feedback text?
  grading_error text?
  grading_attempts int = 0
  answers [PracticeAnswer] order position
  files [PracticeSessionFile] order position
  index (user, subject, status)
  index (user, created_at)
  is_graded = status == graded
  out id subject{id name} mode source question_type chapter_ids: chapter_ids ?? [] status status.label question_count time_limit_minutes started_at expires_at
    remaining_seconds: max(0, floor((expires_at - now).seconds)) if status == in_progress and expires_at
    submitted_at
    is_late: expires_at and submitted_at and submitted_at > expires_at
    graded_at
    score: score if is_graded
    max_score: max_score if is_graded
    percentage: percentage if is_graded
    overall_feedback: overall_feedback if is_graded
    grading_error: grading_error if status == grading_failed
    can_retry_grading: status == grading_failed
    created_at
  out full ... files{id mime: file.mime size: file.size url: file.url} items: answers.map(a => a.out(reveal: is_graded))

model PracticeAnswer
  session PracticeSession
  question Question
  position int
  max_points num = 1
  answer_text text ..10000?
  selected_option text ..10?
  verdict Verdict?
  points num?
  feedback text?
  answered_at time?
  unique (session, question)
  out(reveal = false) position question_id
    question: question.out(reveal: reveal)
    answer_text selected_option answered_at
    verdict: verdict if reveal
    verdict_label: verdict?.label if reveal
    points: points if reveal
    max_points
    feedback: feedback if reveal

model PracticeSessionFile
  session PracticeSession
  file file
  position int = 0
  is_pdf = file.mime == "application/pdf"

type AnswerInput
  question_id int
  answer_text text ..10000?
  selected_option text ..10?

type Grading
  results [GradingResult]
  overall_feedback text?

type GradingResult
  number int
  student_answer text?
  verdict Verdict
  feedback text?

api /api/v1
  get practice(subject_id int?, status PracticeStatus?, mode PracticeMode?)
    PracticeSession.where(user == me).filter(subject_id, status, mode).order(id desc).page

  post practice(subject Subject, mode PracticeMode = practice, source PracticeSource = mixed, question_type PracticeQuestionType = mixed, chapter_ids [int] ..50 distinct = [], question_count int 1..config.max_questions, time_limit_minutes int 5..180?) rate ai
    check not chapter_ids or subject.chapters.where(id in chapter_ids).count == chapter_ids.count else invalid chapter_ids: chapter_mismatch
    check_subject(subject)
    if source == predictions and not subject.latest_predictions: fail no_predictions 422
    if question_type != mcq: ensure_available(me, grade)
    qs = pick(subject, source, question_type, chapter_ids, question_count)
    problem = null
    if qs.count < question_count and source.generates
      more, problem = generate_more(subject, question_type, chapter_ids, question_count - qs.count)
      qs += more
    if qs.count < question_count
      qs += pick(subject, source, question_type, chapter_ids, question_count - qs.count, fresh: false, already: qs)
    if qs.empty: fail problem ?? Error(no_questions_available, 422)
    s = create_session(subject, mode, source, question_type, chapter_ids, qs, time_limit_minutes)
    notice = t(fewer_questions, {count: qs.count, requested: question_count}) if qs.count < question_count
    return s.out(full) status 201 msg(notice ?? t(practice_started)) meta {notice, requested_count: question_count}

  get practice/:session(session PracticeSession)
    session.out(full)

  post practice/:session/submit(session PracticeSession, answers [AnswerInput] ..session.question_count distinct(question_id)?, files [file config.max_file_size jpg jpeg png webp pdf] ..config.max_files?) rate ai
    ids = session.answers.map(question_id)
    for a in answers ?? []
      check a.question_id in ids else invalid answers: question_not_in_session
    check session.status == in_progress else fail session_not_in_progress 409 {status: session.status}
    sent = (answers ?? []).to_map(question_id, it)
    transaction
      for row in session.answers
        a = sent[row.question_id]
        opt = option_key(row.question, a?.selected_option)
        row.answer_text = a?.answer_text
        row.selected_option = opt
        row.answered_at = now if row.answer_text or opt
        if row.question.type.objective: grade_objective(row)
        row.save
      for f, i in files ?? []
        PracticeSessionFile.create(session, file: f, position: i + 1)
      session.update(submitted_at: now)
    if start_grading(session) == limit_reached
      fail daily_limit_reached 429 {...limit_error(me, grade).data, session: session.out(full)} msg grading_limit
    grading_reply(session)

  post practice/:session/retry-grading(session PracticeSession) rate ai
    check session.status == grading_failed else fail cannot_retry_grading 409 {status: session.status}
    if start_grading(session) == limit_reached: fail limit_error(me, grade)
    grading_reply(session)

  delete practice/:session(session PracticeSession)
    check session.status != grading else fail session_busy 409
    session.delete
    return null msg session_deleted

fn grading_reply(s PracticeSession)
  match s.status
    grading: return s.out(full) status 202 msg grading
    grading_failed: return s.out(full) msg(s.grading_error ?? t(grading_failed))
    else: return s.out(full) msg graded

fn start_grading(s PracticeSession) graded|grading|limit_reached
  if to_grade(s).empty
    finish(s)
    return graded
  if not try_consume(s.user, grade)
    s.update(status: grading_failed, grading_error: t(grading_limit))
    return limit_reached
  s.update(status: grading, grading_error: null)
  queue grade_session(s)
  grading

fn generate_more(subject Subject, qtype PracticeQuestionType, chapters [int], needed int)
  if not book_has_content(subject): return [], null
  if not try_consume(me, generate): return [], limit_error(me, generate)
  qs = []
  try
    qs = generate_questions(subject, chapters, qtype, needed, me)
  catch AiError e
    report e
    refund(me, generate)
    return [], Error(ai_unavailable, 503)
  if qs.empty: refund(me, generate)
  return qs, null

fn create_session(subject Subject, mode PracticeMode, source PracticeSource, qtype PracticeQuestionType, chapters [int], qs [Question], time_limit int?) PracticeSession
  if source != predictions: qs = qs.shuffle
  if mode == exam and not time_limit
    written = qs.count(type == written)
    time_limit = clamp(written * config.exam_minutes_written + (qs.count - written) * config.exam_minutes_objective, 5, 180)
  transaction
    s = PracticeSession.create(user: me, subject, mode, source, question_type: qtype, chapter_ids: chapters if chapters, question_count: qs.count, time_limit_minutes: time_limit if mode == exam, started_at: now, expires_at: now + time_limit.minutes if mode == exam)
    for q, i in qs
      PracticeAnswer.create(session: s, question: q, position: i + 1)
    s

fn option_key(q Question, v text?) text?
  if not v: return null
  if q.type == true_false: return true_false_key(v)
  k = v.trim.upper
  k if q.type == mcq and (q.options ?? []).any(key == k)

fn true_false_key(v text?) text?
  if not v?.trim: return null
  first = arabic_normalize(v).split(" ")[0]
  match
    first in ["true", "t", "صح", "صحيح", "صحيحه", "نعم", "yes"]: "true"
    first in ["false", "f", "خطا", "خاطيء", "خاطي", "خاطئه", "خاطيه", "غلط", "no"]: "false"
    else: null

fn pick(subject Subject, source PracticeSource, qtype PracticeQuestionType, chapters [int], count int, fresh = true, already [Question] = []) [Question]
  picked = []
  if count <= 0: return picked
  exclude = already.map(id)
  families = already.map(family_id).filter(it != null)
  set = subject.latest_predictions if source == predictions
  if source == predictions and not set: return picked
  ranked = set?.items.order(rank).map(question_id)
  for origins in tiers(source)
    need = count - picked.count
    if need <= 0: break
    q = subject.questions.where(published and gradable)
      .where(type == written if qtype == written)
      .where(type in [mcq, true_false] if qtype == mcq)
      .where(chapter_id in chapters if chapters)
      .where(origin in origins if origins)
      .where(id not in exclude if exclude)
      .where(id not in PracticeAnswer.where(session.user == me).map(question_id) if fresh)
    q = ranked ? q.where(id in ranked).order_as(id, ranked) : q.shuffle
    for question in q.take(need * 4 + 20)
      if picked.count >= count: break
      if question.family_id
        if question.family_id in families: continue
        families.add(question.family_id)
      picked.add(question)
      exclude.add(question.id)
  picked

fn tiers(s PracticeSource) [[QuestionOrigin]?] = match s
  ministerial: [[ministerial]]
  ai: [[ai_generated]]
  mixed: [[ministerial, manual], [ai_generated]]
  predictions: [null]

fn grade_objective(a PracticeAnswer)
  set_verdict(a, a.selected_option == null ? unanswered : a.selected_option == a.question.correct_option ? correct : incorrect)

fn set_verdict(a PracticeAnswer, v Verdict, feedback text? = null)
  a.verdict = v
  a.points = round(v.points * a.max_points, 2)
  a.feedback = feedback

fn finish(s PracticeSession)
  transaction
    for a in s.answers
      if not a.verdict: set_verdict(a, unanswered)
      a.save
    score = s.answers.sum(points)
    total = s.answers.sum(max_points)
    s.update(status: graded, score: round(score, 2), max_score: round(total, 2), percentage: total > 0 ? round(score * 100 / total, 2) : 0, graded_at: now, grading_error: null)

fn to_grade(s PracticeSession) = s.answers.filter(question.type == written and (not s.files.empty or answer_text))

fn grade_answers(s PracticeSession)
  todo = to_grade(s)
  for a in s.answers
    if a.question.type == written and a not in todo
      set_verdict(a, unanswered)
      a.save
  if todo.empty: return
  r = ai.json(grading_prompt(s, todo, not s.files.empty), Grading, images: s.files.map(file).images(max: 8, pdf_pages: 5), model: config.grading_model, max: 2000 + 600 * todo.count, temp: 0, timeout: 240s, tag: grade, user: s.user, meta: {session_id: s.id})
  results = r.results.to_map(number, it)
  for a in todo
    res = results[a.position]
    v = res?.verdict ?? unanswered
    read = clean_text(res?.student_answer)
    feedback = clean_text(res?.feedback)
    if v == unanswered and a.answer_text: v = incorrect
    if not res: feedback = "لم يُعثر على إجابة لهذا السؤال."
    if not a.answer_text and read: a.answer_text = read.cut(10000)
    set_verdict(a, v, feedback?.cut(3000))
    a.save
  s.update(overall_feedback: clean_text(r.overall_feedback)?.cut(3000))

fn grading_prompt(s PracticeSession, todo [PracticeAnswer], has_images bool) text
  items = todo.map(a => "السؤال {a.position}:\n{a.question.body}\nالإجابة النموذجية:\n{a.question.answer}\nإجابة الطالب المكتوبة:" + (a.answer_text ? "\n---\n{a.answer_text}\n---" : " (لم يكتب إجابة هنا)")).join("\n\n")
  images = has_images ? "\n\nأرفق الطالب صوراً لإجاباته المكتوبة بخط اليد (بالترتيب). اقرأها بعناية، وطابق كل إجابة برقم سؤالها: الأرقام في الورقة هي أرقام الأسئلة أعلاه. إذا أجاب الطالب عن سؤال في الصور وفي النص معاً فاعتمد الإجابة الأكمل." : ""
  """
    أنت مصحّح صارم لأسئلة امتحانات {s.subject.stage?.name ?? "السادس الإعدادي"} الوزارية في العراق، مادة: {s.subject.name}

    الأسئلة التي أُعطيت للطالب، ومع كل سؤال إجابته النموذجية. الإجابة النموذجية هي المرجع الوحيد للتصحيح:

    {items}{images}

    قواعد التصحيح (صارمة):
    - correct: فقط إذا طابقت إجابة الطالب الإجابة النموذجية في مضمونها كاملاً: النتيجة النهائية نفسها مع الوحدة الصحيحة وخطوات حل صحيحة في الرياضيات والعلوم، والإعراب كاملاً (الموقع والعلامة وسببها) في العربية، والكلمة أو الصيغة الصحيحة بإملاء صحيح في الإنكليزية، وكل عناصر التعريف أو التعليل في المواد الأخرى. لا يشترط تطابق الألفاظ إذا كان المعنى كاملاً.
    - partial: فقط إذا كان جزء كامل من أجزاء السؤال صحيحاً تماماً وجزء آخر خطأ أو ناقصاً، أو كانت النتيجة النهائية صحيحة من دون خطوات الحل أو من دون الوحدة.
    - incorrect: في كل حالة أخرى، ومنها: نتيجة خاطئة، إجابة ناقصة أو عامة أو خارج الموضوع، أو كتابة لا تُقرأ.
    - unanswered: إذا لم يكتب الطالب أي إجابة لهذا السؤال.
    - لا تخمّن ما قصده الطالب، ولا تمنح شيئاً على ما لم يُكتب بوضوح.
    - student_answer: إجابة الطالب كما قرأتها (من النص أو الصور)، أو null إذا لم يُجب.
    - feedback بالعربية وباختصار: إذا لم تكن الإجابة صحيحة فاذكر ما الخطأ أو الناقص ثم الإجابة الصحيحة؛ وإذا كانت صحيحة فجملة قصيرة.
    - overall_feedback: تعليق عام قصير عن أداء الطالب ونصيحة واحدة لتحسينه.
    - اكتب الرموز والمعادلات نصاً عادياً (x²، √x، π)، ولا تستخدم LaTeX.

    أعد JSON فقط حسب المخطط، وفيه نتيجة لكل سؤال من الأسئلة أعلاه، برقمه.
    """

job grade_session(s PracticeSession) tries 3 backoff 15s, 60s timeout 10m
  if s.status != grading: return
  s.inc(grading_attempts)
  grade_answers(s)
  finish(s)
  on fail
    if s.status == grading: mark_failed(s)

fn mark_failed(s PracticeSession)
  s.update(status: grading_failed, grading_error: t(grading_failed))
  refund(s.user, grade)
