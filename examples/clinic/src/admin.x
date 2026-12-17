admin /admin color brand login email
  group "Clinic"
    Doctor "Doctor" "Doctors" icon stethoscope
      form
        name
        specialty
        photo max 2MB
        bio rows 4
        fee
        is_active
      table
        photo circular
        name search sort
        specialty badge
        fee
        is_active toggle
        slots.count(taken and starts_at > now) "Upcoming"
      filters specialty is_active
      relation slots "Slot" "Slots"
        form
          starts_at
          length
        table
          starts_at sort
          length
          taken "Booked"
    Appointment "Appointment" "Appointments" icon calendar order starts_at desc
      table
        patient.name search "Patient"
        patient.phone search "Phone"
        doctor.name "Doctor"
        starts_at sort "Start time"
        status badge
      filters status doctor
      bulk complete "Mark completed" icon check success
        records.where(status == booked).update(status: completed)
    User "User" "Users" icon users
      form
        name
        role
        phone required if role == patient
        email required if role == staff
        password
        is_active disabled if record == me
      table
        name
        phone
        email
        role badge
        is_active toggle disabled if record == me
        created_at date "Y-m-d" "Signed up"
