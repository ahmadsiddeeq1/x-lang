<?php
// Already in Trendify's Laravel 12 backend (bodies left out).

namespace App\Models;
class User extends Authenticatable { const STATUS_ACTIVE = 'active'; const STATUS_BANNED = 'banned'; function prefs(): UserSetting {} function isGone(): bool {} }
class Video extends Model { function user(): BelongsTo {} }
class Mention extends Model { protected $fillable = ['user_id', 'mentionable_type', 'mentionable_id']; }

namespace App\Http\Resources;
class UserResource extends JsonResource {}

namespace App\Http\Controllers\Api\V1;
class VideoController extends Controller { function findViewable(string $id, ?User $viewer): Video {} }

namespace App\Services;
class Relationships {
    function blockedIds(?string $userId): array {}
    function mutedIds(?string $userId): array {}
    function audienceAllows(string $audience, User $owner, ?User $actor): bool {}
}
class TextGuard {
    function scan(?string $text, string $surface): ?array {}
    function matchesAny(?string $text, array $words): bool {}
    function mentions(?string $text): array {}
}
class Notifier {
    function notify(User|string $recipient, string $type, ?User $actor = null, ?string $subjectType = null, ?string $subjectId = null, array $data = [], ?string $groupKey = null): ?Notification {}
}
class Stats { function recordEngagement(Video $video, ?User $actor, string $column, int $delta = 1): void {} }

namespace App\Support;
class Cursor { static function encode(?array $state): ?string {} static function decode(?string $cursor): array {} }
class ViewerContext { function user(): ?User {} function primeComments(iterable $comments): void {} function thunderedComment(string $commentId): bool {} }

namespace App\Exceptions;
class ApiException extends RuntimeException {
    function __construct(public string $errorCode, string $message, public int $status = 400, public array $extra = []) {}
    static function forbidden(string $message = 'You can’t do that.', string $code = 'forbidden'): self {}
    static function notFound(string $message = 'Not found.'): self {}
}
