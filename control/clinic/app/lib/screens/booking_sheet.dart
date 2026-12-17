import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api.dart';
import '../models.dart';
import '../providers.dart';

class BookingSheet extends ConsumerStatefulWidget {
  const BookingSheet({super.key, required this.doctor, required this.slot});

  final Doctor doctor;
  final Slot slot;

  @override
  ConsumerState<BookingSheet> createState() => _BookingSheetState();
}

class _BookingSheetState extends ConsumerState<BookingSheet> {
  final _note = TextEditingController();
  var _busy = false;
  String? _error;

  @override
  void dispose() {
    _note.dispose();
    super.dispose();
  }

  Future<void> _book() async {
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await ref.read(apiProvider).book(widget.slot.id, _note.text.trim());
      if (mounted) Navigator.of(context).pop(true);
    } on ApiError catch (e) {
      if (e.code == 'slot_taken' || e.code == 'slot_unavailable') ref.invalidate(doctorProvider(widget.doctor.id));
      if (mounted) {
        setState(() {
          _busy = false;
          _error = e.message;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);

    return Padding(
      padding: EdgeInsets.fromLTRB(24, 0, 24, 24 + MediaQuery.viewInsetsOf(context).bottom),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('Book an appointment', style: theme.textTheme.titleLarge),
          const SizedBox(height: 8),
          Text(widget.doctor.name, style: theme.textTheme.titleMedium),
          Text('${dateTimeText(widget.slot.startsAt)} · ${widget.slot.durationMinutes} min'),
          const SizedBox(height: 16),
          TextField(
            controller: _note,
            maxLength: 300,
            maxLines: 3,
            decoration: const InputDecoration(labelText: 'Note (optional)'),
          ),
          if (_error != null)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: Text(_error!, style: TextStyle(color: theme.colorScheme.error)),
            ),
          FilledButton(
            onPressed: _busy ? null : _book,
            child: _busy
                ? const SizedBox.square(dimension: 20, child: CircularProgressIndicator(strokeWidth: 2))
                : const Text('Book'),
          ),
        ],
      ),
    );
  }
}
