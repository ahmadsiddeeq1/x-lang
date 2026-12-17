enum UserRole
  student "طالب"
  admin "مدير"

enum AiFeature
  book_ocr "قراءة صفحات الكتب"
  bank_extract "قراءة بنوك الأسئلة"
  embedding "الفهرسة"
  generate "توليد أسئلة"
  grade "تصحيح الإجابات"
  explain "شرح الإجابات"
  predict "المرشحات"
  answers "كتابة الإجابات النموذجية"
  fn limited = self in [generate, grade, explain]

model User
  name text 2..100 "الاسم"
  phone phone mobile? unique "رقم الهاتف"
  email email? unique "البريد الإلكتروني"
  password password "كلمة المرور"
  role UserRole = student index "الصلاحية"
  stage Stage? "المرحلة"
  branch Branch? "الفرع"
  is_active bool = true "مفعّل"
  last_login_at time? "آخر دخول"
  sessions [PracticeSession]
  bookmarks [Question] link
  is_admin = role == admin
  out id name phone phone.local role is_admin stage{id name} branch{id name} created_at

model UserDailyUsage
  user User
  day date
  feature AiFeature
  count int = 0
  unique (user, day, feature)
  prune day < today - 60d

fn limit(f AiFeature) int = f.limited ? max(0, config.limits[f] ?? 0) : 0

fn unlimited(u User, f AiFeature) = u.is_admin or limit(f) == 0

fn used(u User, f AiFeature) int = UserDailyUsage.where(user == u and day == today and feature == f).sum(count)

fn remaining(u User, f AiFeature) int? = unlimited(u, f) ? null : max(0, limit(f) - used(u, f))

fn resets_at = (today + 1d).start

fn limit_error(u User, f AiFeature) = Error(daily_limit_reached, 429, {feature: f, limit: limit(f), used: used(u, f), resets_at}, args: {feature: f.label})

fn ensure_available(u User, f AiFeature)
  if remaining(u, f) == 0: fail limit_error(u, f)

fn consume(u User, f AiFeature)
  if not try_consume(u, f): fail limit_error(u, f)

fn try_consume(u User, f AiFeature) bool
  UserDailyUsage.add(user: u, day: today, feature: f)
  UserDailyUsage.where(user == u and day == today and feature == f)
    .where(count < limit(f) if not unlimited(u, f))
    .inc(count) > 0

fn refund(u User, f AiFeature)
  UserDailyUsage.where(user == u and day == today and feature == f).dec(count)

fn usage_summary(u User) = AiFeature.all.filter(limited).to_map(f => f, f => {
  limit: unlimited(u, f) ? null : limit(f)
  used: used(u, f)
  remaining: remaining(u, f)
})

fn check_branch(stage Stage, branch Branch?)
  if not branch
    if stage.branches.any(is_active): invalid branch_id: branch_required
  else if branch.stage != stage or not branch.is_active
    invalid branch_id: branch_mismatch

fn check_subject(s Subject)
  check s.visible_to(me) else fail subject_not_available 403

fn check_question(q Question)
  check q.published and q.subject.visible_to(me) else fail not_found 404

api /api/v1
  post auth/register(name text 2..100, phone phone mobile unique(User), password password confirmed, stage Stage where is_active, branch Branch?, device_name text ..100?) public rate auth
    check_branch(stage, branch)
    u = User.create(name, phone, password, stage, branch, last_login_at: now)
    return login(u, device_name ?? "mobile") status 201 msg registered

  post auth/login(phone text ..30, password text ..255, device_name text ..100?) public rate auth
    u = User.find(phone: phone.as_phone)
    check u and u.password.matches(password) else fail invalid_credentials 401
    check u.is_active else fail account_disabled 403
    u.update(last_login_at: now)
    return login(u, device_name ?? "mobile") msg logged_in

  post auth/logout
    logout()
    return null msg logged_out

  get me
    me

  put me(name text 2..100?, stage Stage? where is_active, branch Branch?)
    s = stage ?? me.stage
    if s and (given(stage) or given(branch))
      check_branch(s, given(branch) ? branch : given(stage) ? null : me.branch)
    if name: me.name = name
    if stage and stage != me.stage
      me.stage = stage
      me.branch = null
    if given(branch): me.branch = branch
    me.save
    return me msg profile_updated

  put me/password(current_password text current, password password confirmed different(current_password))
    me.update(password)
    logout_others()
    return null msg password_changed

  delete me(password text current)
    check not me.is_admin else fail forbidden 403
    me.delete
    return null msg account_deleted

  get usage
    {date: today, timezone: app.timezone, resets_at, features: usage_summary(me)}
