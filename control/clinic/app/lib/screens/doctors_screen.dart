import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../models.dart';
import '../providers.dart';
import '../widgets.dart';

class DoctorsScreen extends ConsumerStatefulWidget {
  const DoctorsScreen({super.key});

  @override
  ConsumerState<DoctorsScreen> createState() => _DoctorsScreenState();
}

class _DoctorsScreenState extends ConsumerState<DoctorsScreen> {
  var _search = '';
  String? _specialty;
  Timer? _debounce;

  @override
  void dispose() {
    _debounce?.cancel();
    super.dispose();
  }

  void _onSearchChanged(String value) {
    _debounce?.cancel();
    _debounce = Timer(const Duration(milliseconds: 400), () => setState(() => _search = value.trim()));
  }

  @override
  Widget build(BuildContext context) {
    final api = ref.watch(apiProvider);
    final signedIn = ref.watch(authProvider).value != null;
    final theme = Theme.of(context);

    return Scaffold(
      appBar: AppBar(
        title: const Text('Doctors'),
        actions: [
          IconButton(
            tooltip: 'My appointments',
            icon: const Icon(Icons.event_note),
            onPressed: () => context.push('/appointments'),
          ),
          signedIn
              ? IconButton(
                  tooltip: 'Sign out',
                  icon: const Icon(Icons.logout),
                  onPressed: () => ref.read(authProvider.notifier).logout(),
                )
              : IconButton(
                  tooltip: 'Sign in',
                  icon: const Icon(Icons.login),
                  onPressed: () => context.push('/login'),
                ),
        ],
      ),
      body: Column(children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 4),
          child: TextField(
            decoration: const InputDecoration(hintText: 'Search doctors', prefixIcon: Icon(Icons.search)),
            textInputAction: TextInputAction.search,
            onChanged: _onSearchChanged,
          ),
        ),
        SizedBox(
          height: 52,
          child: ListView(
            scrollDirection: Axis.horizontal,
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
            children: [
              for (final MapEntry(:key, :value) in [const MapEntry<String?, String>(null, 'All'), ...specialties.entries])
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 4),
                  child: ChoiceChip(
                    label: Text(value),
                    selected: _specialty == key,
                    onSelected: (_) => setState(() => _specialty = key),
                  ),
                ),
            ],
          ),
        ),
        Expanded(
          child: PagedList<Doctor>(
            key: ValueKey('$_search|$_specialty'),
            fetch: (page) => api.doctors(page: page, search: _search, specialty: _specialty),
            emptyText: 'No doctors found',
            itemBuilder: (context, doctor) => ListTile(
              leading: DoctorAvatar(url: doctor.photoUrl),
              title: Text(doctor.name),
              subtitle: Text(doctor.specialtyLabel),
              trailing: Text(feeText(doctor.fee), style: theme.textTheme.labelLarge?.copyWith(color: theme.colorScheme.primary)),
              onTap: () => context.push('/doctors/${doctor.id}'),
            ),
          ),
        ),
      ]),
    );
  }
}
