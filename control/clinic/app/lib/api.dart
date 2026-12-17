import 'dart:io';

import 'package:dio/dio.dart';

import 'models.dart';

const apiUrl = String.fromEnvironment('API_URL', defaultValue: 'http://10.0.2.2:8000');

class ApiError implements Exception {
  const ApiError(this.code, this.message, [this.errors = const {}]);

  final String code;
  final String message;
  final Map<String, List<String>> errors;

  String? field(String name) => errors[name]?.first;

  @override
  String toString() => message;
}

class ApiClient {
  ApiClient() {
    _dio.interceptors.add(InterceptorsWrapper(onRequest: (options, handler) {
      if (token != null) options.headers['Authorization'] = 'Bearer $token';
      handler.next(options);
    }));
  }

  final _dio = Dio(BaseOptions(
    baseUrl: '$apiUrl/api/v1/',
    headers: {'Accept': 'application/json'},
    connectTimeout: const Duration(seconds: 15),
    receiveTimeout: const Duration(seconds: 20),
  ));

  String? token;
  void Function()? onSignedOut;

  static String get _deviceName => 'Clinic app on ${Platform.operatingSystem}';

  Future<(String, User)> register({
    required String name,
    required String phone,
    required String password,
    required String passwordConfirmation,
  }) async =>
      _session(await _call('POST', 'auth/register', body: {
        'name': name,
        'phone': phone,
        'password': password,
        'password_confirmation': passwordConfirmation,
        'device_name': _deviceName,
      }));

  Future<(String, User)> login(String phone, String password) async => _session(
      await _call('POST', 'auth/login', body: {'phone': phone, 'password': password, 'device_name': _deviceName}));

  Future<void> logout() => _call('POST', 'auth/logout');

  Future<User> me() async => User.fromJson((await _call('GET', 'me'))['data']);

  Future<Paged<Doctor>> doctors({int page = 1, String search = '', String? specialty}) async => _paged(
      await _call('GET', 'doctors', query: {
        'page': page,
        if (search.isNotEmpty) 'search': search,
        if (specialty != null) 'specialty': specialty,
      }),
      Doctor.fromJson);

  Future<Doctor> doctor(int id) async => Doctor.fromJson((await _call('GET', 'doctors/$id'))['data']);

  Future<Appointment> book(int slotId, String note) async => Appointment.fromJson(
      (await _call('POST', 'appointments', body: {'slot_id': slotId, if (note.isNotEmpty) 'note': note}))['data']);

  Future<Paged<Appointment>> appointments({int page = 1, String? status}) async => _paged(
      await _call('GET', 'appointments', query: {'page': page, if (status != null) 'status': status}),
      Appointment.fromJson);

  Future<Appointment> cancel(int id) async =>
      Appointment.fromJson((await _call('POST', 'appointments/$id/cancel'))['data']);

  Future<Map<String, dynamic>> _call(String method, String path, {Map<String, dynamic>? query, Object? body}) async {
    try {
      final response = await _dio.request<Map<String, dynamic>>(
        path,
        data: body,
        queryParameters: query,
        options: Options(method: method),
      );
      return response.data!;
    } on DioException catch (e) {
      final data = e.response?.data;
      if (data is! Map || data['success'] != false) {
        throw const ApiError('network_error', 'Could not reach the clinic. Check your connection and try again.');
      }
      final error = ApiError(
        data['code'] as String,
        data['message'] as String,
        {
          for (final entry in ((data['errors'] as Map?) ?? const {}).entries)
            entry.key as String: List<String>.from(entry.value as List),
        },
      );
      if (token != null && (e.response?.statusCode == 401 || error.code == 'account_inactive')) onSignedOut?.call();
      throw error;
    }
  }

  (String, User) _session(Map<String, dynamic> response) =>
      (response['data']['token'] as String, User.fromJson(response['data']['user']));

  Paged<T> _paged<T>(Map<String, dynamic> response, T Function(Map<String, dynamic>) parse) {
    final pagination = response['meta']['pagination'];
    return Paged(
      [for (final item in response['data'] as List) parse(item as Map<String, dynamic>)],
      pagination['current_page'] as int,
      pagination['last_page'] as int,
    );
  }
}
