import 'package:intl/intl.dart';

const specialties = {
  'general_practice': 'General practice',
  'pediatrics': 'Pediatrics',
  'dentistry': 'Dentistry',
  'dermatology': 'Dermatology',
  'cardiology': 'Cardiology',
};

DateTime clinicTime(String iso) => DateTime.parse(iso).toUtc().add(const Duration(hours: 3));

String feeText(int fee) => '$fee IQD';

String dayText(DateTime date) => DateFormat('EEEE, d MMMM').format(date);

String timeText(DateTime date) => DateFormat.jm().format(date);

String dateTimeText(DateTime date) => '${DateFormat('EEE, d MMM y').format(date)} · ${timeText(date)}';

class User {
  const User({required this.id, required this.name, this.phone});

  factory User.fromJson(Map<String, dynamic> json) =>
      User(id: json['id'] as int, name: json['name'] as String, phone: json['phone'] as String?);

  final int id;
  final String name;
  final String? phone;

  Map<String, dynamic> toJson() => {'id': id, 'name': name, 'phone': phone};
}

class Slot {
  const Slot({required this.id, required this.startsAt, required this.durationMinutes});

  factory Slot.fromJson(Map<String, dynamic> json) => Slot(
        id: json['id'] as int,
        startsAt: clinicTime(json['starts_at'] as String),
        durationMinutes: json['duration_minutes'] as int,
      );

  final int id;
  final DateTime startsAt;
  final int durationMinutes;
}

class Doctor {
  const Doctor({
    required this.id,
    required this.name,
    required this.specialty,
    required this.specialtyLabel,
    required this.fee,
    this.photoUrl,
    this.bio,
    this.slots = const [],
  });

  factory Doctor.fromJson(Map<String, dynamic> json) => Doctor(
        id: json['id'] as int,
        name: json['name'] as String,
        specialty: json['specialty'] as String,
        specialtyLabel: json['specialty_label'] as String,
        fee: json['fee'] as int,
        photoUrl: json['photo_url'] as String?,
        bio: json['bio'] as String?,
        slots: [for (final slot in (json['slots'] as List?) ?? const []) Slot.fromJson(slot as Map<String, dynamic>)],
      );

  final int id;
  final String name;
  final String specialty;
  final String specialtyLabel;
  final int fee;
  final String? photoUrl;
  final String? bio;
  final List<Slot> slots;

  Map<DateTime, List<Slot>> get slotsByDay {
    final days = <DateTime, List<Slot>>{};
    for (final slot in slots) {
      final start = slot.startsAt;
      days.putIfAbsent(DateTime.utc(start.year, start.month, start.day), () => []).add(slot);
    }
    return days;
  }
}

class Appointment {
  const Appointment({
    required this.id,
    required this.status,
    required this.statusLabel,
    required this.startsAt,
    required this.durationMinutes,
    required this.doctor,
    required this.canCancel,
    this.note,
  });

  factory Appointment.fromJson(Map<String, dynamic> json) => Appointment(
        id: json['id'] as int,
        status: json['status'] as String,
        statusLabel: json['status_label'] as String,
        startsAt: clinicTime(json['starts_at'] as String),
        durationMinutes: json['duration_minutes'] as int,
        doctor: Doctor.fromJson(json['doctor'] as Map<String, dynamic>),
        canCancel: json['can_cancel'] as bool,
        note: json['note'] as String?,
      );

  final int id;
  final String status;
  final String statusLabel;
  final DateTime startsAt;
  final int durationMinutes;
  final Doctor doctor;
  final bool canCancel;
  final String? note;
}

class Paged<T> {
  const Paged(this.items, this.currentPage, this.lastPage);

  final List<T> items;
  final int currentPage;
  final int lastPage;
}
