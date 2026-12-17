api /api/v1
  post auth/register(name text 2..80, phone phone mobile unique(User), password password confirmed, device_name text ..100) public rate auth
    return login(User.create(name, phone, password, last_sign_in_at: now), device_name) status 201
  post auth/login(phone text ..30, password text, device_name text ..100) public rate auth
    u = User.find(phone: phone.as_phone)
    check u?.password.matches(password) else fail invalid_credentials 401
    check u.is_active else fail account_disabled 403
    u.update(last_sign_in_at: now)
    login(u, device_name)
  post auth/logout
    logout()
  get me
    me
  get doctors(search text ..80?, specialty Specialty?) public
    Doctor.where(is_active).where(name.contains(search) if search).filter(specialty).order(name).page
  get doctors/:doctor public
    check doctor.is_active else fail not_found 404
    doctor.out(full)
  get appointments(status Status?)
    me.appointments.filter(status).order(starts_at desc).page
  post appointments(slot Slot where doctor.is_active and starts_at > now, note text ..300?)
    lock "slot {slot.id}" 10s wait 10s
      check not slot.appointments.any(status == booked) else fail slot_taken 409
      check me.appointments.count(status == booked and starts_at > now) < 3 else fail too_many_bookings 409
      return Appointment.create(patient: me, slot, note) status 201
  post appointments/:appointment/cancel
    check appointment.status == booked else fail not_booked 409
    check appointment.can_cancel else fail too_late_to_cancel 422
    appointment.update(status: cancelled, cancelled_at: now)
    appointment

every hour
  Appointment.where(status == booked and starts_at < now - 24h).update(status: no_show)

messages en
  invalid_credentials "Wrong phone number or password"
  slot_taken "This time has just been booked by someone else"
  too_many_bookings "You can have at most 3 upcoming appointments"
  too_late_to_cancel "Appointments can be cancelled up to 2 hours before they start"
  not_booked "This appointment is not booked"
