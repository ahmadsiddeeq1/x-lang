import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

import 'api.dart';
import 'models.dart';

final apiProvider = Provider<ApiClient>((ref) => ApiClient());

final authProvider = AsyncNotifierProvider<AuthNotifier, User?>(AuthNotifier.new);

final doctorProvider = FutureProvider.autoDispose.family<Doctor, int>((ref, id) => ref.watch(apiProvider).doctor(id));

class AuthNotifier extends AsyncNotifier<User?> {
  static const _storage = FlutterSecureStorage();

  ApiClient get _api => ref.read(apiProvider);

  @override
  Future<User?> build() async {
    _api.onSignedOut = _clear;
    final token = await _storage.read(key: 'token');
    final user = await _storage.read(key: 'user');
    if (token == null || user == null) return null;
    _api.token = token;
    return User.fromJson(jsonDecode(user) as Map<String, dynamic>);
  }

  Future<void> login(String phone, String password) async => _save(await _api.login(phone, password));

  Future<void> register(String name, String phone, String password, String passwordConfirmation) async => _save(
      await _api.register(name: name, phone: phone, password: password, passwordConfirmation: passwordConfirmation));

  Future<void> logout() async {
    await _api.logout().catchError((_) {});
    await _clear();
  }

  Future<void> _save((String, User) session) async {
    final (token, user) = session;
    _api.token = token;
    await _storage.write(key: 'token', value: token);
    await _storage.write(key: 'user', value: jsonEncode(user.toJson()));
    state = AsyncData(user);
  }

  Future<void> _clear() async {
    _api.token = null;
    await _storage.deleteAll();
    state = const AsyncData(null);
  }
}
