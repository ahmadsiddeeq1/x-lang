import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import 'screens/appointments_screen.dart';
import 'screens/doctor_screen.dart';
import 'screens/doctors_screen.dart';
import 'screens/login_screen.dart';
import 'screens/register_screen.dart';

const brandColor = Color(0xFF0E7C66);

final router = GoRouter(routes: [
  GoRoute(
    path: '/',
    builder: (context, state) => const DoctorsScreen(),
    routes: [
      GoRoute(
        path: 'doctors/:id',
        builder: (context, state) => DoctorScreen(id: int.parse(state.pathParameters['id']!)),
      ),
      GoRoute(path: 'appointments', builder: (context, state) => const AppointmentsScreen()),
      GoRoute(path: 'login', builder: (context, state) => const LoginScreen()),
      GoRoute(path: 'register', builder: (context, state) => const RegisterScreen()),
    ],
  ),
]);

void main() => runApp(const ProviderScope(child: ClinicApp()));

class ClinicApp extends StatelessWidget {
  const ClinicApp({super.key});

  @override
  Widget build(BuildContext context) => MaterialApp.router(
        title: 'Clinic',
        debugShowCheckedModeBanner: false,
        theme: ThemeData(colorScheme: ColorScheme.fromSeed(seedColor: brandColor, primary: brandColor)),
        routerConfig: router,
      );
}
