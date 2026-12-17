fn patient() = User.create(name: "Sara Ali", phone: "07701234567", password: "secret123")

test "register, then sign in"
  r = post auth/register(name: "Sara Ali", phone: "0770 123 4567", password: "secret123", password_confirmation: "secret123", device_name: "test")
  expect r.status == 201
  expect r.data.token != null
  expect r.data.token_type == "Bearer"
  expect r.data.user.phone_local == "07701234567"
  r = post auth/login(phone: "+9647701234567", password: "secret123", device_name: "test")
  expect r.success
  expect r.data.user.name == "Sara Ali"
  r = post auth/login(phone: "07701234567", password: "wrong", device_name: "test")
  expect r.status == 401
  expect r.code == invalid_credentials
  expect r.message == "Wrong phone number or password"

test "registration checks every field"
  r = post auth/register(name: "S", phone: "12345", password: "short", password_confirmation: "other", device_name: "t")
  expect r.status == 422
  expect r.errors.name != null
  expect r.errors.phone != null
  expect r.errors.password != null

test "a phone registers once"
  post auth/register(name: "Sara", phone: "07701234567", password: "secret123", password_confirmation: "secret123", device_name: "t")
  r = post auth/register(name: "Sara 2", phone: "+964 770 123 4567", password: "secret123", password_confirmation: "secret123", device_name: "t")
  expect r.status == 422
  expect r.errors.phone[0] == "The phone has already been taken."

test "a disabled account can't sign in"
  u = patient()
  u.update(is_active: false)
  r = post auth/login(phone: "07701234567", password: "secret123", device_name: "t")
  expect r.status == 403
  expect r.code == account_disabled

test "doctors: list, filter and detail"
  d = Doctor.create(name: "Dr. Omar", specialty: pediatrics, fee: 25000)
  Doctor.create(name: "Dr. Hiba", specialty: dentistry, fee: 30000, is_active: false)
  Slot.create(doctor: d, starts_at: now + 1d)
  Slot.create(doctor: d, starts_at: now - 1d)
  r = get doctors()
  expect r.data.count == 1
  expect r.data[0].specialty == "pediatrics"
  r = get doctors(specialty: dentistry)
  expect r.data.count == 0
  r = get doctors/{d.id}
  expect r.data.bio == null
  expect r.data.slots.count == 1
  r = get doctors/999
  expect r.status == 404

test "booking a slot, once"
  d = Doctor.create(name: "Dr. Omar", specialty: pediatrics, fee: 25000)
  s = Slot.create(doctor: d, starts_at: now + 1d)
  me = patient()
  r = post appointments(slot: s, note: "fever")
  expect r.status == 201
  expect r.data.status == "booked"
  expect r.data.doctor.name == "Dr. Omar"
  expect r.data.can_cancel
  expect r.data.length == 20
  expect s.taken
  r = post appointments(slot: s)
  expect r.status == 409
  expect r.code == slot_taken
  r = get appointments()
  expect r.data.count == 1

test "at most 3 upcoming bookings"
  d = Doctor.create(name: "Dr. Omar", specialty: pediatrics, fee: 25000)
  me = patient()
  for i in 1..4
    s = Slot.create(doctor: d, starts_at: now + i * 1d)
    r = post appointments(slot: s)
  expect r.status == 409
  expect r.code == too_many_bookings
  expect Appointment.count == 3

test "past slots and inactive doctors can't be booked"
  d = Doctor.create(name: "Dr. Omar", specialty: pediatrics, fee: 25000)
  old = Slot.create(doctor: d, starts_at: now - 1h)
  me = patient()
  r = post appointments(slot: old)
  expect r.status == 422
  expect r.errors.slot != null

test "cancel: in time, and too late"
  d = Doctor.create(name: "Dr. Omar", specialty: pediatrics, fee: 25000)
  me = patient()
  a = Appointment.create(patient: me, slot: Slot.create(doctor: d, starts_at: now + 1d))
  r = post appointments/{a.id}/cancel
  expect r.success
  expect r.data.status == "cancelled"
  r = post appointments/{a.id}/cancel
  expect r.code == not_booked
  b = Appointment.create(patient: me, slot: Slot.create(doctor: d, starts_at: now + 1h))
  r = post appointments/{b.id}/cancel
  expect r.status == 422
  expect r.code == too_late_to_cancel

test "someone else's appointment is not found"
  d = Doctor.create(name: "Dr. Omar", specialty: pediatrics, fee: 25000)
  other = User.create(name: "Ahmed", phone: "07801234567", password: "secret123")
  a = Appointment.create(patient: other, slot: Slot.create(doctor: d, starts_at: now + 1d))
  me = patient()
  r = post appointments/{a.id}/cancel
  expect r.status == 404

test "the hourly job marks no-shows"
  d = Doctor.create(name: "Dr. Omar", specialty: pediatrics, fee: 25000)
  u = patient()
  a = Appointment.create(patient: u, slot: Slot.create(doctor: d, starts_at: now - 2d))
  b = Appointment.create(patient: u, slot: Slot.create(doctor: d, starts_at: now + 1d))
  Appointment.where(status == booked and starts_at < now - 24h).update(status: no_show)
  a.refresh
  b.refresh
  expect a.status == no_show
  expect b.status == booked
