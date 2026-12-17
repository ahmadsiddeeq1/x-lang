fn student(stage Stage) = User.create(name: "سارة", phone: "07701234567", password: "secret123", stage)

test "register needs a branch when the stage has branches"
  s = Stage.create(name: "السادس الإعدادي")
  b = Branch.create(stage: s, name: "علمي")
  r = post auth/register(name: "سارة", phone: "07701234567", password: "secret123", password_confirmation: "secret123", stage: s)
  expect r.status == 422
  expect r.errors.branch_id != null
  r = post auth/register(name: "سارة", phone: "07701234567", password: "secret123", password_confirmation: "secret123", stage: s, branch: b)
  expect r.status == 201
  expect r.message == "Registered"
  expect r.data.user.stage.name == "السادس الإعدادي"
  expect r.data.user.branch.id == b.id
  expect r.data.user.phone == "+9647701234567"

test "an inactive stage can't be chosen"
  s = Stage.create(name: "قديم", is_active: false)
  r = post auth/register(name: "سارة", phone: "07701234567", password: "secret123", password_confirmation: "secret123", stage: s)
  expect r.status == 422
  expect r.errors.stage != null
  expect r.message == "البيانات المدخلة غير صحيحة."

test "login, me and the profile"
  s = Stage.create(name: "الثالث المتوسط")
  u = student(s)
  r = post auth/login(phone: "0770 123 4567", password: "secret123")
  expect r.success
  expect r.data.token != null
  me = u
  r = get me
  expect r.data.phone_local == "07701234567"
  expect r.data.is_admin == false
  s2 = Stage.create(name: "السادس الإعدادي")
  r = put me(name: "سارة علي", stage: s2)
  expect r.message == "Profile updated"
  expect r.data.name == "سارة علي"
  expect r.data.stage.id == s2.id
  expect r.data.branch == null

test "changing the password"
  u = student(Stage.create(name: "الثالث المتوسط"))
  me = u
  r = put me/password(current_password: "wrong", password: "newsecret1", password_confirmation: "newsecret1")
  expect r.status == 422
  expect r.errors.current_password != null
  r = put me/password(current_password: "secret123", password: "secret123", password_confirmation: "secret123")
  expect r.errors.password != null
  r = put me/password(current_password: "secret123", password: "newsecret1", password_confirmation: "newsecret1")
  expect r.success
  me = null
  r = post auth/login(phone: "07701234567", password: "newsecret1")
  expect r.success

test "deleting the account"
  me = student(Stage.create(name: "الثالث المتوسط"))
  r = delete me(password: "secret123")
  expect r.success
  expect User.count == 0

test "daily usage limits"
  u = student(Stage.create(name: "الثالث المتوسط"))
  me = u
  r = get usage
  expect r.data.features.explain.limit == 20
  expect r.data.features.explain.used == 0
  expect try_consume(u, explain)
  expect used(u, explain) == 1
  r = get usage
  expect r.data.features.explain.remaining == 19
  refund(u, explain)
  expect used(u, explain) == 0
  for i in 1..10
    expect try_consume(u, generate)
  expect not try_consume(u, generate)
  expect remaining(u, generate) == 0
  failed = false
  try
    consume(u, generate)
  catch e
    failed = true
    expect e.code == "daily_limit_reached"
    expect e.status == 429
    expect e.data.limit == 10
  expect failed

test "admins are not limited"
  a = User.create(name: "مدير", phone: "07801234567", password: "secret123", role: admin)
  for i in 1..12
    expect try_consume(a, generate)
  expect remaining(a, generate) == null

test "stages: active ones, in order, with active branches"
  s = Stage.create(name: "السادس", sort_order: 2)
  Stage.create(name: "قديم", is_active: false)
  Stage.create(name: "الثالث", sort_order: 1)
  Branch.create(stage: s, name: "علمي")
  Branch.create(stage: s, name: "أدبي", is_active: false)
  r = get stages
  expect r.data.count == 2
  expect r.data[0].name == "الثالث"
  expect r.data[1].branches.count == 1
  expect r.data[1].branches[0].name == "علمي"

test "questions of a subject: filters, search and bookmarks"
  s = Stage.create(name: "السادس")
  me = student(s)
  sub = Subject.create(stage: s, name: "الفيزياء")
  q1 = Question.create(subject: sub, origin: ministerial, type: mcq, status: published, body: "ما وحدة القوة؟", options: [{key: "a", text: "نيوتن"}, {key: "b", text: "جول"}], correct_option: "a", year: 2023, round: first)
  q2 = Question.create(subject: sub, origin: manual, status: published, body: "عرّف السرعة", year: 2022)
  Question.create(subject: sub, origin: manual, status: draft, body: "مسودة")
  r = get subjects/{sub.id}/questions
  expect r.data.count == 2
  expect r.data[0].id == q1.id
  expect r.data[0].options[0].label == "a"
  expect r.data[0].exam_label == "وزاري 2023 - الدور الأول"
  expect r.data[0].correct_option == "a"
  r = get subjects/{sub.id}/questions(type: mcq)
  expect r.data.count == 1
  r = get subjects/{sub.id}/questions(search: "السرعة")
  expect r.data.count == 1
  expect r.data[0].id == q2.id
  r = post questions/{q2.id}/bookmark
  expect r.data.is_bookmarked
  r = get subjects/{sub.id}/questions(bookmarked: true)
  expect r.data.count == 1
  expect r.data[0].is_bookmarked
  r = get bookmarks
  expect r.data.count == 1
  delete questions/{q2.id}/bookmark
  r = get bookmarks
  expect r.data.count == 0

test "a subject of another stage is hidden"
  s = Stage.create(name: "السادس")
  other = Stage.create(name: "الثالث")
  me = student(s)
  sub = Subject.create(stage: other, name: "الكيمياء")
  r = get subjects/{sub.id}/questions
  expect r.status == 403
  expect r.code == subject_not_available

test "a grading that fails is marked failed and refunded"
  s = Stage.create(name: "السادس")
  me = student(s)
  sub = Subject.create(stage: s, name: "الفيزياء")
  q = Question.create(subject: sub, origin: manual, status: published, body: "عرّف السرعة", answer: "المسافة المقطوعة في وحدة الزمن")
  ps = PracticeSession.create(user: me, subject: sub, question_count: 1, started_at: now)
  PracticeAnswer.create(session: ps, question: q, position: 1)
  # grade_written is an extern fn, so here the grading job fails and its on fail runs
  r = post practice/{ps.id}/submit(answers: [{question_id: q.id, answer_text: "المسافة على الزمن"}])
  expect r.status == 202
  ps = PracticeSession.find(ps.id)
  expect ps.status == grading_failed
  expect ps.grading_attempts == 1
  expect used(me, grade) == 0
