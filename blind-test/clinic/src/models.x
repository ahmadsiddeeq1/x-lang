enum Specialty
  general_practice "General practice"
  pediatrics "Pediatrics"
  dentistry "Dentistry"
  dermatology "Dermatology"
  cardiology "Cardiology"

enum Status (color)
  booked "Booked" info
  cancelled "Cancelled" gray
  completed "Completed" success
  no_show "No-show" danger

model User
  name text 2..80
  phone phone mobile? unique
  email email? unique
  password password
  role patient|staff = patient
  is_active bool = true "Active"
  last_sign_in_at time?
  appointments [Appointment]
  out id name phone.local email

model Doctor
  name text 2..80
  specialty Specialty
  photo image?
  bio text ..1000?
  fee int 0.. "Fee (IQD)"
  is_active bool = true "Active"
  slots [Slot] order starts_at
  out id name specialty photo.url fee
  out full ... bio slots.where(not taken and starts_at > now and starts_at < now + 14d)

model Slot
  doctor Doctor
  starts_at time "Start time"
  length int 10..120 = 20 "Length (min)"
  appointments [Appointment]
  unique (doctor, starts_at)
  taken = appointments.any(status == booked)
  out id starts_at length

model Appointment owner patient
  patient User
  slot Slot
  status Status = booked
  note text ..300?
  cancelled_at time?
  starts_at = slot.starts_at
  doctor = slot.doctor
  can_cancel = status == booked and starts_at >= now + 2h
  out id status note starts_at can_cancel doctor{id name specialty photo.url} length: slot.length
