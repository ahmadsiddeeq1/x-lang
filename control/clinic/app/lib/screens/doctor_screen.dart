import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:fluttertoast/fluttertoast.dart';
import 'package:go_router/go_router.dart';

import '../models.dart';
import '../providers.dart';
import '../widgets.dart';
import 'booking_sheet.dart';

class DoctorScreen extends ConsumerWidget {
  const DoctorScreen({super.key, required this.id});

  final int id;

  Future<void> _pickSlot(BuildContext context, WidgetRef ref, Doctor doctor, Slot slot) async {
    final signedIn = ref.read(authProvider).value != null || await context.push<bool>('/login') == true;
    if (!signedIn || !context.mounted) return;

    final booked = await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      showDragHandle: true,
      builder: (context) => BookingSheet(doctor: doctor, slot: slot),
    );
    if (booked != true || !context.mounted) return;

    Fluttertoast.showToast(msg: 'Booked');
    ref.invalidate(doctorProvider(id));
    context.go('/appointments');
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final theme = Theme.of(context);

    return Scaffold(
      appBar: AppBar(),
      body: ref.watch(doctorProvider(id)).when(
            loading: () => const Center(child: CircularProgressIndicator()),
            error: (error, _) => Center(
              child: ErrorRetry(message: '$error', onRetry: () => ref.invalidate(doctorProvider(id))),
            ),
            data: (doctor) => RefreshIndicator(
              onRefresh: () => ref.refresh(doctorProvider(id).future),
              child: ListView(
                padding: const EdgeInsets.all(16),
                children: [
                  Center(child: DoctorAvatar(url: doctor.photoUrl, radius: 56)),
                  const SizedBox(height: 12),
                  Text(doctor.name, textAlign: TextAlign.center, style: theme.textTheme.headlineSmall),
                  Text(doctor.specialtyLabel, textAlign: TextAlign.center, style: theme.textTheme.titleMedium),
                  const SizedBox(height: 4),
                  Text(
                    feeText(doctor.fee),
                    textAlign: TextAlign.center,
                    style: theme.textTheme.titleMedium?.copyWith(color: theme.colorScheme.primary),
                  ),
                  if (doctor.bio?.isNotEmpty ?? false) ...[
                    const SizedBox(height: 16),
                    Text(doctor.bio!, style: theme.textTheme.bodyMedium),
                  ],
                  const SizedBox(height: 24),
                  Text('Available times', style: theme.textTheme.titleLarge),
                  if (doctor.slots.isEmpty)
                    const Padding(
                      padding: EdgeInsets.symmetric(vertical: 16),
                      child: Text('No free times in the next 14 days'),
                    ),
                  for (final MapEntry(key: day, value: slots) in doctor.slotsByDay.entries) ...[
                    Padding(
                      padding: const EdgeInsets.only(top: 16, bottom: 8),
                      child: Text(dayText(day), style: theme.textTheme.titleSmall),
                    ),
                    Wrap(spacing: 8, runSpacing: 8, children: [
                      for (final slot in slots)
                        ActionChip(
                          label: Text(timeText(slot.startsAt)),
                          onPressed: () => _pickSlot(context, ref, doctor, slot),
                        ),
                    ]),
                  ],
                ],
              ),
            ),
          ),
    );
  }
}
