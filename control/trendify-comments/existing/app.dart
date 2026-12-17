// Already in Trendify's Flutter app (bodies left out).

// lib/core/models.dart
typedef Json = Map<String, dynamic>;
Json asJson(dynamic v);
List<T> parseList<T>(dynamic data, T Function(Json) f);
class UserSummary { factory UserSummary.fromJson(Json j); final String id; final String? username; final String displayName; final String? avatarUrl; final bool isVerified; final bool isDeleted; }
class Video { final Json j; String get id; final UserSummary? author; int comments; bool allowComments; bool get isOwner; }
class PageResult<T> { PageResult(this.items, this.nextCursor); final List<T> items; final String? nextCursor; }

// lib/core/paged.dart
class PagedController<T> extends ChangeNotifier {
  PagedController(Future<PageResult<T>> Function(String? cursor) fetch);
  List<T> items; bool loading; bool initialized; bool hasMore; Object? error;
  Future<void> refresh(); Future<void> loadMore(); void removeWhere(bool Function(T) test); void insertFirst(T item); void changed();
}

// lib/core/session.dart, lib/core/api/api_client.dart
final apiProvider = Provider<ApiClient>(...);
final sessionProvider = NotifierProvider<SessionController, SessionState>(...);
class SessionState { bool get signedIn; }
class ApiClient {
  Future<dynamic> get(String path, {Map<String, dynamic>? query});
  Future<dynamic> post(String path, {Object? data, Map<String, dynamic>? query});
  Future<dynamic> put(String path, {Object? data});
  Future<dynamic> delete(String path, {Object? data, Map<String, dynamic>? query});
}

// lib/core/theme.dart, lib/core/format.dart
const brandColor = Color(...), brandDeep = Color(...), thunderColor = Color(...);
String compactCount(int n);
String timeAgo(DateTime? t);

// lib/widgets/common.dart, lib/widgets/link_text.dart, lib/widgets/report_sheet.dart
class Avatar extends StatelessWidget { const Avatar({super.key, this.url, this.name, this.size = 40, this.ring = false}); }
class VerifiedBadge extends StatelessWidget { const VerifiedBadge({super.key, this.size = 15}); }
class EmptyState extends StatelessWidget { const EmptyState({super.key, required this.icon, required this.title, this.message, this.action}); }
class LinkText extends StatefulWidget { const LinkText(this.text, {super.key, this.style, this.maxLines, this.linkColor}); }
void showSnack(BuildContext context, String message);
void showError(BuildContext context, Object error);
bool requireLogin(BuildContext context, WidgetRef ref);
Future<void> showReportSheet(BuildContext context, WidgetRef ref, {required String type, required String id});

// lib/features/extras/captions.dart, lib/features/extras/extras.dart
class TranslateLink extends ConsumerStatefulWidget { const TranslateLink({super.key, required this.type, required this.id, this.style}); }
bool extrasFeature(WidgetRef ref, String key);
class RemixArgs { const RemixArgs.reply(Comment comment, Video video); }
