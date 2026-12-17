admin /admin brand app.name color indigo font Cairo collapsible login email
  group "المحتوى"
    Subject "مادة" "المواد الدراسية" icon book-open reorder sort_order
      form
        section "المادة" cols 2
          stage preload reset branches
          name placeholder "مثال: الفيزياء"
          branches multiple preload options stage?.branches help "اتركه فارغاً إذا كانت المادة لكل فروع المرحلة."
          sort_order
          description rows 3 full
        section "الشكل في التطبيق" cols 3
          icon max 2MB dir subject-icons
          color
          is_active "مفعّلة (تظهر للطلاب)"
      table
        icon circular ""
        name search sort "المادة"
        stage.name sort
        branches.name badge empty "كل الفروع"
        chapters.count "الفصول"
        questions.count(published) "الأسئلة المنشورة"
        books.count "الكتب"
        is_active toggle
      filters stage is_active
      delete warn "سيُحذف كل محتوى المادة: الفصول والكتب وبنوك الأسئلة والأسئلة والمرشحات وتمارين الطلاب فيها. لإخفائها عن الطلاب فقط أوقف «مفعّلة»." bulk
      relation chapters "فصل" "الفصول" reorder sort_order
        form cols 2
          number
          title placeholder "مثال: الحث الكهرومغناطيسي"
          book options subject.books help "مع أرقام الصفحات: تُربط نصوص الكتاب بهذا الفصل بدقة."
          weight help "اختياري. يُستخدم لترتيب الفصول في المرشحات."
          page_from
          page_to
          sort_order
          is_active
        table
          number empty "—" "الرقم"
          title search wrap "الفصل"
          book.title empty "—" optional
          pages: page_from ? "{page_from} - {page_to ?? page_from}" : null empty "—" "الصفحات"
          questions.count(published) "الأسئلة المنشورة"
          is_active icon
        delete warn "تبقى أسئلة الفصل لكن بدون فصل."
  group "الطلاب"
    User "مستخدم" "المستخدمون" icon users order id desc
      form
        section "الحساب" cols 2
          name
          role disabled if record == me
          phone placeholder "07XXXXXXXXX" required if role == student help "يسجّل الطالب الدخول به في التطبيق."
          email required if role == admin help "يسجّل المدير الدخول به في لوحة التحكم."
          password reveal help "اتركها فارغة لإبقاء كلمة المرور الحالية. تغييرها يُخرج المستخدم من كل أجهزته." if editing
          is_active disabled if record == me help "الحساب الموقوف لا يستطيع استخدام التطبيق." "الحساب مفعّل"
        section "الدراسة" cols 2 if role == student
          stage preload reset branch
          branch preload options stage?.branches
      table
        name search sort
        phone search empty "—" "الهاتف"
        email search empty "—" hidden "البريد"
        role badge color(role == admin ? warning : gray)
        stage.name empty "—" optional
        branch.name empty "—" optional
        sessions.count sort "التمارين"
        is_active toggle disabled if record == me
          on change
            if not record.is_active: revoke_tokens(record)
        last_login_at since sort empty "—"
        created_at date "Y-m-d" sort hidden "التسجيل"
      filters role stage branch is_active
      delete warn "يُحذف الحساب وكل تمارينه وإجاباته نهائياً. لإيقافه مؤقتاً أوقف «مفعّل»." hidden if record == me
      bulk deactivate "إيقاف الحسابات" icon no-symbol danger confirm "لا يستطيع أصحابها استخدام التطبيق حتى تعيد تفعيلها. حسابك لا يتأثر."
        users = records.where(id != me.id)
        users.update(is_active: false)
        revoke_tokens(users)
        toast "أُوقف {users.count} حساب"
      bulk activate "تفعيل الحسابات" icon check-circle success
        records.update(is_active: true)
        toast "فُعّل {records.count} حساب"
      on save
        if changed(password) or changed(is_active) and not record.is_active: revoke_tokens(record)
