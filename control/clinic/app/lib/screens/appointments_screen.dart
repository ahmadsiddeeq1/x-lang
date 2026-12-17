import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:fluttertoast/fluttertoast.dart';
import 'package:go_router/go_router.dart';

import '../api.dart';
import '../models.dart';
import '../providers.dart';
import '../widgets.dart';

class AppointmentsScreen extends ConsumerStatefulWidget {
  const AppointmentsScreen({super.key});

  @override
  ConsumerState<AppointmentsScreen> createState() => _AppointmentsScreenState();
}

class _AppointmentsScreenState extends ConsumerState<AppointmentsScreen> {
  var _version = 0;

  Future<void> _cancel(Appointment appointment) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Cancel appointment?'),
        content: Text('Your appointment with ${appointment.doctor.name} on ${dateTimeText(appointment.startsAt)} will be cancelled.'),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context, false), child: const Text('Keep it')),
          FilledButton(onPressed: () => Navigator.pop(context, true), child: const Text('Cancel appointment')),
        ],
      ),
    );
    if (confirmed != true) return;

    try {
      await ref.read(apiProvider).cancel(appointment.id);
      Fluttertoast.showToast(msg: 'Appointment cancelled');
    } on ApiError catch (e) {
      Fluttertoast.showToast(msg: e.message);
    }
    if (mounted) setState(() => _version++);
  }

  @override
  Widget build(BuildContext context) {
    final auth = ref.watch(authProvider);
    final api = ref.watch(apiProvider);

    return Scaffold(
      appBar: AppBar(title: const Text('My appointments')),
      body: switch (auth) {
        AsyncData(value: != null) => PagedList<Appointment>(
            key: ValueKey(_version),
            fetch: (page) => api.appointments(page: page),
            emptyText: 'No appointments yet',
            itemBuilder: (context, appointment) => _AppointmentCard(
              appointment: appointment,
              onCancel: () => _cancel(appointment),
            ),
          ),
        AsyncData() => Center(
            child: Column(mainAxisSize: MainAxisSize.min, children: [
              const Text('Sign in to see your appointments'),
              const SizedBox(height: 12),
              FilledButton(onPressed: () => context.push('/login'), child: const Text('Sign in')),
            ]),
          ),
        _ => const Center(child: CircularProgressIndicator()),
      },
    );
  }
}

class _AppointmentCard extends StatelessWidget {
  const _AppointmentCard({required this.appointment, required this.onCancel});

  final Appointment appointment;
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) => Card(
        margin: const EdgeInsets.fromLTRB(16, 8, 16, 0),
        child: Column(crossAxisAlignment: CrossAxisAlignment.end, children: [
          ListTile(
            leading: DoctorAvatar(url: appointment.doctor.photoUrl),
            title: Text(appointment.doctor.name),
            subtitle: Text('${appointment.doctor.specialtyLabel}\n${dateTimeText(appointment.startsAt)}'),
            isThreeLine: true,
            trailing: StatusTag(status: appointment.status, label: appointment.statusLabel),
          ),
          if (appointment.canCancel)
            Padding(
              padding: const EdgeInsets.only(right: 8, bottom: 4),
              child: TextButton(onPressed: onCancel, child: const Text('Cancel')),
            ),
        ]),
      );
}
