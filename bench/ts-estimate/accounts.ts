import { app, auth, enumOf, model, api, endpoint, reply, fail, invalid, ApiError, login, logout, logoutOthers } from 'xts'
import { text, phone, email, password, bool, time, date, int, ref, many, link, type Row } from 'xts/types'
import { me, now, today, config, asPhone, limit as rate } from 'xts/runtime'
import { Stage, Branch, Subject, Question, PracticeSession } from './catalog'

export const quiz = app('quiz', {
  targets: ['api', 'admin'],
  db: 'mysql',
  locale: 'ar',
  region: 'IQ',
  timezone: 'Asia/Baghdad',
  rates: {
    api: rate(120, 'min'),
    auth: [rate(10, 'min', 'ip'), rate(5, 'min', (r) => asPhone(r.body.phone) ?? r.ip)],
    ai: rate(15, 'min'),
  },
})

export const UserRole = enumOf({ student: 'طالب', admin: 'مدير' })

export const AiFeature = enumOf(
  {
    book_ocr: 'قراءة صفحات الكتب',
    bank_extract: 'قراءة بنوك الأسئلة',
    embedding: 'الفهرسة',
    generate: 'توليد أسئلة',
    grade: 'تصحيح الإجابات',
    explain: 'شرح الإجابات',
    predict: 'المرشحات',
    answers: 'كتابة الإجابات النموذجية',
  },
  { limited: (f) => ['generate', 'grade', 'explain'].includes(f) },
)
export type AiFeature = keyof typeof AiFeature.values

export const User = model('users', {
  name: text(2, 100).label('الاسم'),
  phone: phone().mobile().nullable().unique().label('رقم الهاتف'),
  email: email().nullable().unique().label('البريد الإلكتروني'),
  password: password().label('كلمة المرور'),
  role: UserRole.field().default('student').index().label('الصلاحية'),
  stage: ref(() => Stage).nullable().label('المرحلة'),
  branch: ref(() => Branch).nullable().label('الفرع'),
  isActive: bool().default(true).label('مفعّل'),
  lastLoginAt: time().nullable().label('آخر دخول'),
  sessions: many(() => PracticeSession),
  bookmarks: link(() => Question),
}).computed({ isAdmin: (u) => u.role === 'admin' })
  .out(['id', 'name', 'phone', 'phone.local', 'role', 'isAdmin', { stage: ['id', 'name'] }, { branch: ['id', 'name'] }, 'createdAt'])
export type User = Row<typeof User>

export const UserDailyUsage = model('user_daily_usages', {
  user: ref(() => User),
  day: date(),
  feature: AiFeature.field(),
  count: int().default(0),
})
  .unique(['user', 'day', 'feature'])
  .prune((r) => r.day.lt(today().minus({ days: 60 })))

export const signIn = auth({
  user: User,
  login: ['phone', 'password'],
  token: config.tokenDays,
  active: 'isActive',
  admin: (u) => u.role === 'admin',
})

const usage = (u: User, f: AiFeature) => UserDailyUsage.where({ user: u, day: today(), feature: f })

export const limit = (f: AiFeature) => (AiFeature.limited(f) ? Math.max(0, config.limits[f] ?? 0) : 0)

export const unlimited = (u: User, f: AiFeature) => u.isAdmin || limit(f) === 0

export const used = (u: User, f: AiFeature) => usage(u, f).sum('count')

export const remaining = async (u: User, f: AiFeature) =>
  unlimited(u, f) ? null : Math.max(0, limit(f) - (await used(u, f)))

export const resetsAt = () => today().plus({ days: 1 }).startOf('day')

export const limitError = async (u: User, f: AiFeature) =>
  new ApiError('daily_limit_reached', 429, {
    data: { feature: f, limit: limit(f), used: await used(u, f), resets_at: resetsAt() },
    args: { feature: AiFeature.label(f) },
  })

export async function ensureAvailable(u: User, f: AiFeature) {
  if ((await remaining(u, f)) === 0) throw await limitError(u, f)
}

export async function consume(u: User, f: AiFeature) {
  if (!(await tryConsume(u, f))) throw await limitError(u, f)
}

export async function tryConsume(u: User, f: AiFeature) {
  await UserDailyUsage.insertIgnore({ user: u, day: today(), feature: f })
  const q = unlimited(u, f) ? usage(u, f) : usage(u, f).where({ count: { lt: limit(f) } })
  return (await q.inc('count')) > 0
}

export const refund = (u: User, f: AiFeature) => usage(u, f).dec('count')

export const usageSummary = async (u: User) =>
  Object.fromEntries(
    await Promise.all(
      AiFeature.keys.filter(AiFeature.limited).map(async (f) => [
        f,
        { limit: unlimited(u, f) ? null : limit(f), used: await used(u, f), remaining: await remaining(u, f) },
      ]),
    ),
  )

export async function checkBranch(stage: Row<typeof Stage>, branch: Row<typeof Branch> | null) {
  if (!branch) {
    if (await stage.branches.any({ isActive: true })) invalid('branch_id', 'branch_required')
  } else if (branch.stageId !== stage.id || !branch.isActive) {
    invalid('branch_id', 'branch_mismatch')
  }
}

export async function checkSubject(s: Row<typeof Subject>) {
  if (!(await s.visibleTo(me()))) fail('subject_not_available', 403)
}

export async function checkQuestion(q: Row<typeof Question>) {
  if (!q.published || !(await (await q.subject).visibleTo(me()))) fail('not_found', 404)
}

export const v1 = api('/api/v1', {
  'post auth/register': endpoint({
    public: true,
    rate: 'auth',
    params: {
      name: text(2, 100),
      phone: phone().mobile().unique(User),
      password: password().confirmed(),
      stage: ref(Stage).where({ isActive: true }),
      branch: ref(Branch).nullable(),
      device_name: text(0, 100).nullable(),
    },
    async handle({ name, phone, password, stage, branch, device_name }) {
      await checkBranch(stage, branch)
      const u = await User.create({ name, phone, password, stage, branch, lastLoginAt: now() })
      return reply(await login(u, device_name ?? 'mobile'), { status: 201, msg: 'registered' })
    },
  }),

  'post auth/login': endpoint({
    public: true,
    rate: 'auth',
    params: { phone: text(0, 30), password: text(0, 255), device_name: text(0, 100).nullable() },
    async handle({ phone, password, device_name }) {
      const u = await User.find({ phone: asPhone(phone) })
      if (!u || !u.password.matches(password)) fail('invalid_credentials', 401)
      if (!u.isActive) fail('account_disabled', 403)
      await u.update({ lastLoginAt: now() })
      return reply(await login(u, device_name ?? 'mobile'), { msg: 'logged_in' })
    },
  }),

  'post auth/logout': endpoint({
    async handle() {
      await logout()
      return reply(null, { msg: 'logged_out' })
    },
  }),

  'get me': endpoint({ handle: () => me() }),

  'put me': endpoint({
    params: {
      name: text(2, 100).nullable(),
      stage: ref(Stage).where({ isActive: true }).nullable(),
      branch: ref(Branch).nullable(),
    },
    async handle({ name, stage, branch }, { given }) {
      const u = me()
      const s = stage ?? (await u.stage)
      if (s && (given('stage') || given('branch'))) {
        await checkBranch(s, given('branch') ? branch : given('stage') ? null : await u.branch)
      }
      if (name) u.name = name
      if (stage && stage.id !== u.stageId) {
        u.stage = stage
        u.branch = null
      }
      if (given('branch')) u.branch = branch
      await u.save()
      return reply(u, { msg: 'profile_updated' })
    },
  }),

  'put me/password': endpoint({
    params: { current_password: text().current(), password: password().confirmed().different('current_password') },
    async handle({ password }) {
      await me().update({ password })
      await logoutOthers()
      return reply(null, { msg: 'password_changed' })
    },
  }),

  'delete me': endpoint({
    params: { password: text().current() },
    async handle() {
      if (me().isAdmin) fail('forbidden', 403)
      await me().delete()
      return reply(null, { msg: 'account_deleted' })
    },
  }),

  'get usage': endpoint({
    handle: async () => ({
      date: today(),
      timezone: app.timezone,
      resets_at: resetsAt(),
      features: await usageSummary(me()),
    }),
  }),
})
