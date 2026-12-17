import { admin, group, resource, relation, section, field, col, bulk, toast } from 'xts/admin'
import { revokeTokens } from 'xts'
import { me } from 'xts/runtime'
import { Subject } from './catalog'
import { User } from './accounts'

export const panel = admin('/admin', {
  brand: (app) => app.name,
  color: 'indigo',
  font: 'Cairo',
  collapsible: true,
  login: 'email',
  groups: [
    group('المحتوى', [
      resource(Subject, {
        label: ['مادة', 'المواد الدراسية'],
        icon: 'book-open',
        reorder: 'sortOrder',
        form: [
          section('المادة', { cols: 2 }, [
            field('stage', { preload: true, reset: 'branches' }),
            field('name', { placeholder: 'مثال: الفيزياء' }),
            field('branches', {
              multiple: true,
              preload: true,
              options: (f) => f.stage?.branches,
              help: 'اتركه فارغاً إذا كانت المادة لكل فروع المرحلة.',
            }),
            field('sortOrder'),
            field('description', { rows: 3, full: true }),
          ]),
          section('الشكل في التطبيق', { cols: 3 }, [
            field('icon', { maxSize: '2MB', dir: 'subject-icons' }),
            field('color'),
            field('isActive', { label: 'مفعّلة (تظهر للطلاب)' }),
          ]),
        ],
        table: [
          col('icon', { circular: true, label: '' }),
          col('name', { search: true, sort: true, label: 'المادة' }),
          col('stage.name', { sort: true }),
          col('branches.name', { badge: true, empty: 'كل الفروع' }),
          col('chapters.count', { label: 'الفصول' }),
          col((s) => s.questions.count({ published: true }), { label: 'الأسئلة المنشورة' }),
          col('books.count', { label: 'الكتب' }),
          col('isActive', { toggle: true }),
        ],
        filters: ['stage', 'isActive'],
        delete: {
          warn: 'سيُحذف كل محتوى المادة: الفصول والكتب وبنوك الأسئلة والأسئلة والمرشحات وتمارين الطلاب فيها. لإخفائها عن الطلاب فقط أوقف «مفعّلة».',
          bulk: true,
        },
        relations: [
          relation('chapters', {
            label: ['فصل', 'الفصول'],
            reorder: 'sortOrder',
            form: {
              cols: 2,
              fields: [
                field('number'),
                field('title', { placeholder: 'مثال: الحث الكهرومغناطيسي' }),
                field('book', { options: (f) => f.subject.books, help: 'مع أرقام الصفحات: تُربط نصوص الكتاب بهذا الفصل بدقة.' }),
                field('weight', { help: 'اختياري. يُستخدم لترتيب الفصول في المرشحات.' }),
                field('pageFrom'),
                field('pageTo'),
                field('sortOrder'),
                field('isActive'),
              ],
            },
            table: [
              col('number', { empty: '—', label: 'الرقم' }),
              col('title', { search: true, wrap: true, label: 'الفصل' }),
              col('book.title', { empty: '—', optional: true }),
              col((c) => (c.pageFrom ? `${c.pageFrom} - ${c.pageTo ?? c.pageFrom}` : null), { empty: '—', label: 'الصفحات' }),
              col((c) => c.questions.count({ published: true }), { label: 'الأسئلة المنشورة' }),
              col('isActive', { icon: true }),
            ],
            delete: { warn: 'تبقى أسئلة الفصل لكن بدون فصل.' },
          }),
        ],
      }),
    ]),
    group('الطلاب', [
      resource(User, {
        label: ['مستخدم', 'المستخدمون'],
        icon: 'users',
        order: ['id', 'desc'],
        form: [
          section('الحساب', { cols: 2 }, [
            field('name'),
            field('role', { disabled: (f) => f.record?.id === me().id }),
            field('phone', {
              placeholder: '07XXXXXXXXX',
              required: (f) => f.role === 'student',
              help: 'يسجّل الطالب الدخول به في التطبيق.',
            }),
            field('email', { required: (f) => f.role === 'admin', help: 'يسجّل المدير الدخول به في لوحة التحكم.' }),
            field('password', {
              reveal: true,
              help: (f) => (f.editing ? 'اتركها فارغة لإبقاء كلمة المرور الحالية. تغييرها يُخرج المستخدم من كل أجهزته.' : null),
            }),
            field('isActive', {
              disabled: (f) => f.record?.id === me().id,
              help: 'الحساب الموقوف لا يستطيع استخدام التطبيق.',
              label: 'الحساب مفعّل',
            }),
          ]),
          section('الدراسة', { cols: 2, visible: (f) => f.role === 'student' }, [
            field('stage', { preload: true, reset: 'branch' }),
            field('branch', { preload: true, options: (f) => f.stage?.branches }),
          ]),
        ],
        table: [
          col('name', { search: true, sort: true }),
          col('phone', { search: true, empty: '—', label: 'الهاتف' }),
          col('email', { search: true, empty: '—', hidden: true, label: 'البريد' }),
          col('role', { badge: true, color: (u) => (u.role === 'admin' ? 'warning' : 'gray') }),
          col('stage.name', { empty: '—', optional: true }),
          col('branch.name', { empty: '—', optional: true }),
          col('sessions.count', { sort: true, label: 'التمارين' }),
          col('isActive', {
            toggle: true,
            disabled: (u) => u.id === me().id,
            onChange: async (u) => {
              if (!u.isActive) await revokeTokens(u)
            },
          }),
          col('lastLoginAt', { since: true, sort: true, empty: '—' }),
          col('createdAt', { date: 'Y-m-d', sort: true, hidden: true, label: 'التسجيل' }),
        ],
        filters: ['role', 'stage', 'branch', 'isActive'],
        delete: {
          warn: 'يُحذف الحساب وكل تمارينه وإجاباته نهائياً. لإيقافه مؤقتاً أوقف «مفعّل».',
          hidden: (u) => u.id === me().id,
        },
        bulk: [
          bulk('deactivate', 'إيقاف الحسابات', {
            icon: 'no-symbol',
            color: 'danger',
            confirm: 'لا يستطيع أصحابها استخدام التطبيق حتى تعيد تفعيلها. حسابك لا يتأثر.',
            async run(records) {
              const users = records.where({ id: { not: me().id } })
              await users.update({ isActive: false })
              await revokeTokens(users)
              toast(`أُوقف ${await users.count()} حساب`)
            },
          }),
          bulk('activate', 'تفعيل الحسابات', {
            icon: 'check-circle',
            color: 'success',
            async run(records) {
              await records.update({ isActive: true })
              toast(`فُعّل ${await records.count()} حساب`)
            },
          }),
        ],
        async onSave(u, changed) {
          if (changed('password') || (changed('isActive') && !u.isActive)) await revokeTokens(u)
        },
      }),
    ]),
  ],
})
