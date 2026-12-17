enum ExamRound (short, sort int)
  first "الدور الأول" "د1" 1
  second "الدور الثاني" "د2" 2
  third "الدور الثالث" "د3" 3
  preliminary "الدور التمهيدي" "تمهيدي" 0
  other "دور آخر" "دور آخر" 4

enum QuestionType
  written "مقالي"
  mcq "اختيار من متعدد"
  true_false "صح أو خطأ"
  fn objective = self != written

enum QuestionOrigin (color)
  ministerial "وزاري" success
  ai_generated "ذكاء اصطناعي" info
  manual "إضافي" gray

enum QuestionStatus (color)
  draft "مسودة" warning
  published "منشور" success
  rejected "مرفوض" danger

enum Difficulty
  easy "سهل"
  medium "متوسط"
  hard "صعب"

fn exam_round(t text?) ExamRound?
  if not t?.trim: return null
  r = ExamRound.parse(t.trim.lower)
  if r: return r
  t = " {arabic_normalize(t)} "
  match
    t.contains("تمهيدي"): preliminary
    t.matches(/(?:^|\s)(?:(?:ال)?ثالث|د\s*3(?!\d)|دور\s*3(?!\d)|third|3rd)(?=\s|$)/): third
    t.matches(/(?:^|\s)(?:(?:ال)?ثاني|د\s*2(?!\d)|دور\s*2(?!\d)|second|2nd)(?=\s|$)/): second
    t.matches(/(?:^|\s)(?:(?:ال)?اول|د\s*1(?!\d)|دور\s*1(?!\d)|first|1st)(?=\s|$)/): first
    else: null

model Stage
  name text ..100
  has_ministerial_exam bool = true
  sort_order int = 0
  is_active bool = true
  branches [Branch] order sort_order, id
  subjects [Subject]
  out id name has_ministerial_exam branches.where(is_active){id name}

model Branch
  stage Stage
  name text ..100
  sort_order int = 0
  is_active bool = true
  subjects [Subject] link

model Subject
  stage Stage "المرحلة"
  name text ..150 "اسم المادة"
  description text? "الوصف"
  icon image? "الأيقونة"
  color color? "اللون"
  sort_order int = 0 "الترتيب"
  is_active bool = true "مفعّلة"
  branches [Branch] link "الفروع"
  chapters [Chapter] order sort_order, number, id
  books [Book]
  questions [Question]
  sources [QuestionSource]
  prediction_sets [PredictionSet]
  index (stage, is_active)
  fn visible_to(u User) = is_active and (u.is_admin or stage == u.stage and (not u.branch or branches.empty or u.branch in branches))
  has_book = books.any(status == ready)
  fn latest_predictions = prediction_sets.where(status == published).order(published_at desc).first
  out id name description icon.url color stage_id
    questions_count: questions.count(published)
    ministerial_questions_count: questions.count(published and origin == ministerial)
    chapters_count: chapters.count(is_active)
    has_book
    has_predictions: prediction_sets.any(status == published)
  out full ... chapters.where(is_active) exam_years: exam_years(self)

model Chapter
  subject Subject
  number int 1..99? "رقم الفصل"
  title text ..255 "عنوان الفصل"
  book Book? "الكتاب"
  page_from int 1..? "من صفحة"
  page_to int 1..? "إلى صفحة"
  weight num 0..100? "وزن الفصل في الامتحان (%)"
  sort_order int = 0 "الترتيب"
  is_active bool = true "مفعّل"
  questions [Question]
  index (subject, number)
  label = number ? "الفصل {number}: {title}" : title
  out id number title label questions_count: questions.count(published)
  on save
    if created or changed(book, page_from, page_to): assign_book_chunks()
  fn assign_book_chunks()
    BookChunk.where(chapter == self).update(chapter: null)
    if book and page_from
      BookChunk.where(book == self.book and page_from in self.page_from..(self.page_to ?? self.page_from)).update(chapter: self)

type Option
  key text
  label text?
  text text

model Question
  subject Subject
  chapter Chapter?
  source QuestionSource? on delete cascade
  book Book?
  family QuestionFamily?
  origin QuestionOrigin
  type QuestionType = written
  status QuestionStatus = draft
  body text
  answer text?
  explanation text?
  options [Option]?
  correct_option text ..10?
  year int?
  round ExamRound?
  marks num?
  difficulty Difficulty?
  image image?
  page int?
  position int = 0
  chapter_heading text?
  exam_tag text?
  embedding json? hidden
  meta json?
  creator User?
  bookmarked_by [User] link
  index (subject, status, type)
  index (subject, chapter)
  index (subject, year)
  index (source, page, position)
  published = status == published
  gradable = type == written ? answer != null : correct_option != null
  missing_answer = type == written ? answer == null : correct_option == null
  exam_label = year ? "وزاري {year}" + (round ? " - {round.label}" : "") : null
  fn vector = decode_vector(embedding)
  fn option_label(key text?) text?
    if not key: return null
    if type == true_false: return key == "true" ? "صح" : "خطأ"
    o = options?.find(o => o.key == key)
    o ? "{o.label ?? key}) {o.text}" : key
  fn app_options = match type
    mcq: (options ?? []).map({key, label: label ?? key, text})
    true_false: [{key: "true", label: "صح", text: "صح"}, {key: "false", label: "خطأ", text: "خطأ"}]
    else: null
  out(reveal = true) id subject_id chapter{id number title} type origin origin.label body
    options: app_options
    image.url year round round.label exam_label marks difficulty
    has_answer: answer != null or correct_option != null
    answer: answer if reveal
    correct_option: correct_option if reveal
    has_explanation: explanation != null
    is_bookmarked: me in bookmarked_by

fn exam_years(s Subject) = s.questions.where(published and origin == ministerial and year != null)
  .group(year, round).count
  .group(year)
  .map((year, rows) => {year, count: rows.sum(count), rounds: rows.sort(round?.sort ?? 9).map({round, label: round?.label, count})})
  .sort(year desc)

fn explanation_for(q Question) text
  if q.explanation: return q.explanation
  lock "question-explain:{q.id}" 150s wait 120s
    q.refresh
    if q.explanation: return q.explanation
    consume(me, explain)
    t = ""
    try
      t = write_explanation(q)
    catch AiError e
      report e
    if not t
      refund(me, explain)
      fail ai_unavailable 503
    q.update(explanation: t)
    t

fn write_explanation(q Question) text
  stage = q.subject.stage?.name
  details = "Question:\n{q.body}"
  if q.type == mcq
    details += "\nOptions:\n" + (q.options ?? []).map(o => "{o.label ?? o.key}) {o.text}").join("\n")
  if q.type.objective and q.correct_option
    details += "\nCorrect answer: {q.option_label(q.correct_option)}"
  details += q.answer ? "\nModel answer:\n{q.answer}" : "\nThere is no model answer: solve the question correctly yourself first."
  passages = book_passages(q, 3)
  if passages
    details += "\n\nTextbook passages:\n" + passages.map((c, i) => "[{i + 1}] {c.content}").join("\n\n")
  prompt = """
    You are a patient Iraqi teacher of the school subject "{q.subject.name}"{stage ? " ({stage})" : ""}. Explain to a student how to answer the question below and why the answer is right, step by step, so they can answer a similar question in the ministerial exam.
    - Write in the language of the question (Arabic for Arabic questions), simply and clearly.
    - The model answer is the correct answer. Use the textbook passages for the reasoning when they help.
    - Calculations: the law used, the steps, and the result with its unit. Multiple choice: why the right option is right and the others are wrong. True/false: why the statement is true or false.
    - About 250 words at most. Plain text; numbered steps are fine. No Markdown symbols (#, *, **) and no LaTeX: write math with ordinary symbols (x², √x, π, H₂O).

    {details}
    """
  t = ai.text(prompt, model: config.text_model, max: 1500, temp: 0.3, tag: explain, meta: {question_id: q.id})
  t = t.trim.replace(/^#{1,6}\s*/m, "").replace(/\*\*(.+?)\*\*/, "$1").replace(/^\s*[*•]\s+/m, "- ")
  (plain_math(t) ?? t).trim

api /api/v1
  get stages public
    Stage.where(is_active).order(sort_order, id)

  get subjects
    Subject.where(visible_to(me)).order(sort_order, id)

  get subjects/:subject
    check_subject(subject)
    subject.out(full)

  get subjects/:subject/questions(chapter_id int?, year int 1980..2100?, round ExamRound?, type QuestionType?, origin QuestionOrigin?, search text ..100?, bookmarked bool?)
    check_subject(subject)
    subject.questions.where(published)
      .filter(chapter_id, year, round, type, origin)
      .where(body.contains(search) if search)
      .where(me in bookmarked_by if bookmarked)
      .order(year desc nulls last, chapter, id)
      .page

  get questions/:question
    check_question(question)
    question

  post questions/:question/explain rate ai
    check_question(question)
    cached = question.explanation != null
    {question_id: question.id, explanation: explanation_for(question), cached}

  get bookmarks(subject_id int?)
    me.bookmarks.where(published).filter(subject_id).order(link.created_at desc).page

  post questions/:question/bookmark
    check_question(question)
    me.bookmarks.add(question)
    return {question_id: question.id, is_bookmarked: true} msg bookmarked

  delete questions/:question/bookmark
    me.bookmarks.remove(question)
    return {question_id: question.id, is_bookmarked: false} msg unbookmarked
