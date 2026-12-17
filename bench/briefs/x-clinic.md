You are testing a new programming language called X, using nothing but its guide. Your job is to write a small but complete app in X.

Rules (they are the point of the test, so follow them strictly):
1. Read the guide in full first: C:\Users\a\Music\x-lang\docs\SPEC.md. It is the only documentation of X that exists.
2. Your project is C:\Users\a\Music\x-lang\blind-test\clinic. Write the app in its src folder, in one or more .x files (src\app.x for the app, auth and config blocks; split the rest as you see fit).
3. Read nothing else. Do not open, list or search any other folder under C:\Users\a\Music\x-lang (samples, proto, bench, docs other than SPEC.md, or other blind-test folders), and do not look for other X code on this computer. The test is whether the guide alone is enough.
4. Do not run any commands: no X compiler is available to you. Use only Read (on SPEC.md and your own files) and Write.
5. Follow the guide's forms exactly. Write the app as compactly as the guide allows, with no comments in the code. Where the guide doesn't cover something you need, choose the form most consistent with the guide and note it in your report, not in the code.

## The app
A clinic in Baghdad: patients book appointments with doctors from their phones, and staff manage everything in an admin panel.

Setup: targets are the API, Android, iOS and the admin panel. MySQL. Region IQ, timezone Asia/Baghdad, English UI. Brand color #0E7C66. Patients sign in with phone number and password; tokens last 90 days; deactivated accounts can't use the app. Staff are users with the staff role; they sign in to the admin panel with their email.

Data:
- Users: name (2 to 80 characters), phone (mobile, unique; required for patients), email (unique; required for staff), password, role (patient or staff), active flag, last sign-in time.
- Doctors: name, specialty (General practice, Pediatrics, Dentistry, Dermatology, Cardiology), photo, a short bio (up to 1000 characters), consultation fee in IQD (a whole number, 0 or more), active flag.
- Slots: a time when a doctor can see one patient: the doctor, the start time, and the length in minutes (10 to 120, default 20). A doctor can't have two slots starting at the same time.
- Appointments: the patient, the slot, a status (booked, cancelled, completed, no-show), an optional note from the patient (up to 300 characters) and the cancellation time.

Rules:
- Patients only see active doctors, and only free slots that start in the future. A slot is free when it has no booked appointment.
- Booking: the slot must be free and in the future; a patient can have at most 3 upcoming booked appointments; when two patients book the same slot at the same moment, only one may succeed.
- A patient can cancel their own booked appointment until 2 hours before it starts; the slot becomes free again.
- Every hour, booked appointments that started more than 24 hours ago become no-show.

API (JSON with the standard envelope, under /api/v1):
- register (name, phone, password with confirmation, device name), log in (phone, password, device name; returns the token), log out, get my profile.
- list doctors: optional name search and specialty filter, paginated; each with id, name, specialty, photo URL and fee.
- doctor detail: the doctor with their free slots in the next 14 days, earliest first (each slot: id, start time, length).
- book a slot (slot id, optional note): returns the appointment.
- my appointments: optional status filter, paginated, latest start first; each with id, status, note, start time, length, the doctor (id, name, specialty, photo URL) and whether it can still be cancelled.
- cancel one of my appointments.
Use clear error codes, such as slot_taken (409), too_many_bookings (409) and too_late_to_cancel (422).

Admin panel (staff only):
- Doctors: a form with name, specialty, photo (up to 2 MB), bio, fee and active; a table with the round photo, name (searchable, sortable), specialty as a badge, fee, an active toggle and the number of upcoming booked appointments; filters for specialty and active. Each doctor has a Slots tab to add and edit their slots (start time, length), with a table of start time (sortable), length and whether it is booked.
- Appointments: a table with the patient's name and phone (searchable), the doctor, the start time (sortable, latest first) and the status as a colored badge (booked blue, completed green, cancelled gray, no-show red); filters for status and doctor; a bulk action "Mark completed" that changes only booked ones. No create form.
- Users: a form (name, role, phone, email, password, active) and a table with name, phone, email, role badge, an active toggle (staff can't deactivate themselves) and the sign-up date.

App screens (Android and iOS):
1. Doctors (the home screen): a search box, specialty chips (All plus each specialty) that filter the list, and a list of doctors with photo, name, specialty and fee (like "25000 IQD"); tapping one opens the doctor screen. Empty state: "No doctors found".
2. Doctor: photo, name, specialty, bio and fee; the free slots grouped by day, each day a heading and its times as chips. Tapping a time asks the user to sign in if needed, then opens a booking sheet with the time, an optional note and a Book button. On success: toast "Booked" and go to My appointments; on an error, show it.
3. My appointments: a list with the doctor's photo and name, the date and time and a status tag, newest first, with pull to refresh; a Cancel button on appointments that can still be cancelled, which asks for confirmation first.
4. Sign in and Register screens (phone and password; Register also asks for the name and the password confirmation); after success, go back to where the user came from.

When you're done, reply with: the files you wrote and their line counts; every place where the guide didn't cover what you needed or was ambiguous (file:line, what you needed, what you wrote); and anything from the brief you left out, and why.