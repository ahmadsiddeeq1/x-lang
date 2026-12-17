screen Doctors route "/"
  state search = ""
  state specialty Specialty? = null
  items = paged get doctors(search, specialty)
  fn mine()
    if need_login(): go "/appointments"
  col
    row pad 12 gap 8
      input search hint "Search doctors" expand
      icon_button event -> mine()
    row scroll gap 8 pad(12, 0, 12, 8)
      chip "All" color(specialty == null ? brand : muted) -> specialty = null
      for s in Specialty.all
        chip (s.label) color(specialty == s ? brand : muted) -> specialty = s
    list items as d expand
      empty search_off "No doctors found"
      row pad 12 gap 12 -> go "/doctors/{d.id}"
        image d.photo_url size(56)
        col expand
          text d.name bold
          text d.specialty.label muted
        text "{d.fee} IQD" brand bold

screen DoctorPage(id int) route "/doctors/:id"
  d = get doctors/{id}
  fn pick(s Slot)
    if need_login(): open BookSlot(s)
  col scroll pad 16 gap 8
    image d.photo_url size(120) center
    text d.name bold 22
    text d.specialty.label muted
    text "{d.fee} IQD" brand bold
    text d.bio
    for g in d.slots.group(starts_at.format("l j M"))
      text g.key bold
      row scroll gap 8
        for s in g.items
          chip (s.starts_at.format("H:i")) -> pick(s)

sheet BookSlot(s Slot)
  state note = ""
  fn book()
    try
      post appointments(slot: s, note)
      back
      toast "Booked"
      go "/appointments"
    catch e
      error e
  col pad 16 gap 12 safe
    text s.starts_at.format("l j M, H:i") bold 18
    input note hint "Note (optional)" lines 2..4 max 300
    button "Book" -> book()

screen MyAppointments route "/appointments"
  items = paged get appointments
  fn ask(a Appointment)
    menu
      item event_busy "Cancel appointment" error -> cancel(a)
  fn cancel(a Appointment)
    try
      post appointments/{a.id}/cancel
      items.refresh
    catch e
      error e
  list items as a
    empty event "No appointments yet"
    row pad 12 gap 12
      image a.doctor.photo_url size(48)
      col expand
        text a.doctor.name bold
        text a.starts_at.format("D j M, H:i") muted
        tag (a.status.label)
      button "Cancel" if a.can_cancel -> ask(a)

screen SignIn route "/login"
  state phone = ""
  state password password = ""
  fn submit()
    try
      post auth/login(phone, password, device_name: "mobile")
      back
    catch e
      error e
  col pad 24 gap 12 safe
    text "Sign in" bold 24
    input phone hint "Phone number"
    input password hint "Password"
    button "Sign in" -> submit()
    button "Create an account" -> go "/register"

screen Register route "/register"
  state name = ""
  state phone = ""
  state password password = ""
  state password_confirmation password = ""
  fn submit()
    try
      post auth/register(name, phone, password, password_confirmation, device_name: "mobile")
      back
      back
    catch e
      error e
  col pad 24 gap 12 safe
    text "Create account" bold 24
    input name hint "Name"
    input phone hint "Phone number"
    input password hint "Password"
    input password_confirmation hint "Confirm password"
    button "Register" -> submit()
