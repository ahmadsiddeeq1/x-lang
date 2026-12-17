<?php

namespace App\Http\Controllers\Api\V1;

use App\Exceptions\ApiException;
use App\Http\Controllers\Controller;
use App\Http\Resources\CommentResource;
use App\Models\Comment;
use App\Models\Mention;
use App\Models\User;
use App\Models\Video;
use App\Services\Notifier;
use App\Services\Relationships;
use App\Services\Stats;
use App\Services\TextGuard;
use App\Support\Cursor;
use App\Support\ViewerContext;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Pagination\Cursor as PageCursor;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Str;

class CommentController extends Controller
{
    public function __construct(private ViewerContext $context, private Notifier $notifier) {}

    public function index(Request $request, string $id): array
    {
        $viewer = $this->context->user();
        $video = $this->video($id, $viewer);
        $query = $video->comments()->whereNull('parent_id')->visibleTo($viewer)->orderByDesc('is_pinned');
        if ($request->query('sort') !== 'newest') {
            $query->orderByDesc('creator_liked')->orderByDesc('thunders_count')->orderByDesc('replies_count');
        }

        return $this->page($request, $video, $query->latest()->orderByDesc('id')) + [
            'meta' => ['comments_count' => $video->comments_count, 'allow_comments' => (bool) $video->allow_comments],
        ];
    }

    public function replies(Request $request, Comment $comment): array
    {
        $viewer = $this->context->user();
        $video = $this->video($comment->video_id, $viewer);

        return $this->page($request, $video, $comment->replies()->visibleTo($viewer)->oldest()->orderBy('id'));
    }

    public function store(Request $request, string $id, TextGuard $guard, Relationships $relationships, Stats $stats): JsonResponse
    {
        $data = $request->validate([
            'body' => ['required', 'string', 'max:'.config('trendify.limits.comment_max')],
            'parent_id' => ['nullable', 'ulid'],
            'reply_to_user_id' => ['nullable', 'ulid', 'exists:users,id'],
        ]);
        $user = $request->user();
        $video = $this->video($id, $user);
        $isCreator = $user->id === $video->user_id;

        if (! $video->allow_comments && ! $isCreator) {
            throw ApiException::forbidden('Comments are turned off for this video.', 'comments_off');
        }
        if (! $relationships->audienceAllows('who_can_comment', $video->user, $user)) {
            throw ApiException::forbidden('The creator limited who can comment.', 'comments_limited');
        }
        $scan = $guard->scan($data['body'], 'comments');
        if (($scan['action'] ?? null) === 'block') {
            throw new ApiException('blocked_term', "Your comment contains words that aren't allowed.", 422);
        }
        $held = ($scan['action'] ?? null) === 'review'
            || (! $isCreator && $guard->matchesAny($data['body'], $video->user->prefs()->comment_filters ?? []));

        $parent = $replyTo = null;
        if (isset($data['parent_id'])) {
            $replied = $video->comments()->where('status', Comment::STATUS_VISIBLE)->find($data['parent_id'])
                ?? throw ApiException::notFound('That comment was deleted.');
            $parent = $replied->parent ?? $replied;
            $replyTo = $replied->parent_id ? $replied->user_id : ($data['reply_to_user_id'] ?? null);
        }

        $comment = DB::transaction(function () use ($video, $user, $parent, $replyTo, $data, $held) {
            $comment = $video->comments()->create([
                'user_id' => $user->id,
                'parent_id' => $parent?->id,
                'reply_to_user_id' => $replyTo,
                'body' => $data['body'],
                'status' => $held ? Comment::STATUS_HELD : Comment::STATUS_VISIBLE,
            ]);
            if (! $held) {
                $parent?->increment('replies_count');
                $video->increment('comments_count');
            }

            return $comment;
        });

        if (! $held) {
            $stats->recordEngagement($video, $user, 'comments');
            $payload = ['video_id' => $video->id, 'excerpt' => Str::substr($comment->body, 0, 80), 'thumbnail_path' => $video->thumbnail_path];
            $notified = [$user->id];
            foreach ([[$parent?->user_id, 'reply'], [$replyTo, 'reply'], [$video->user_id, 'comment']] as [$recipient, $type]) {
                if ($recipient && ! in_array($recipient, $notified, true)) {
                    $notified[] = $recipient;
                    $this->notifier->notify($recipient, $type, $user, 'comment', $comment->id, $payload);
                }
            }
            foreach (User::whereIn('username', $guard->mentions($comment->body))->whereNotIn('id', $notified)->get() as $mentioned) {
                if ($relationships->audienceAllows('who_can_mention', $mentioned, $user)) {
                    Mention::create(['user_id' => $mentioned->id, 'mentionable_type' => 'comment', 'mentionable_id' => $comment->id]);
                    $this->notifier->notify($mentioned, 'mention', $user, 'comment', $comment->id, $payload);
                }
            }
        }

        return response()->json(new CommentResource($comment->setRelation('video', $video)->load(['user', 'replyTo'])), 201);
    }

    public function destroy(Request $request, Comment $comment): array
    {
        if (! in_array($request->user()->id, [$comment->user_id, $comment->video->user_id], true)) {
            throw ApiException::forbidden();
        }

        DB::transaction(function () use ($comment) {
            $removed = $comment->isVisible() ? 1 : 0;
            if (! $comment->parent_id) {
                $removed += $comment->replies()->where('status', Comment::STATUS_VISIBLE)->count();
                $comment->replies()->delete();
            } elseif ($removed) {
                $comment->parent()->decrement('replies_count');
            }
            if ($removed) {
                $comment->video()->decrement('comments_count', $removed);
            }
            $comment->delete();
        });

        return ['deleted' => true];
    }

    public function thunder(Request $request, Comment $comment): array
    {
        if (! $comment->isVisible()) {
            throw ApiException::notFound();
        }
        $user = $request->user();
        $video = $this->video($comment->video_id, $user);

        if (DB::table('comment_thunders')->insertOrIgnore(['comment_id' => $comment->id, 'user_id' => $user->id, 'created_at' => now()])) {
            $comment->increment('thunders_count', 1, $user->id === $video->user_id ? ['creator_liked' => true] : []);
            $this->notifier->notify($comment->user_id, 'comment_thunder', $user, 'comment', $comment->id, [
                'video_id' => $video->id,
                'excerpt' => Str::substr($comment->body, 0, 60),
            ], "comment_thunder:{$comment->id}");
        }

        return ['thundered' => true, 'thunders_count' => $comment->thunders_count, 'creator_liked' => $comment->creator_liked];
    }

    public function unthunder(Request $request, Comment $comment): array
    {
        $user = $request->user();
        if (DB::table('comment_thunders')->where(['comment_id' => $comment->id, 'user_id' => $user->id])->delete()) {
            $comment->decrement('thunders_count', 1, $user->id === $comment->video->user_id ? ['creator_liked' => false] : []);
        }

        return ['thundered' => false, 'thunders_count' => $comment->thunders_count];
    }

    public function pin(Request $request, Comment $comment): array
    {
        $this->ensureCreator($request, $comment);
        if ($comment->parent_id) {
            throw new ApiException('cannot_pin_reply', 'Only top-level comments can be pinned.', 422);
        }

        DB::transaction(function () use ($comment) {
            $comment->video->comments()->where('is_pinned', true)->update(['is_pinned' => false]);
            $comment->update(['is_pinned' => true]);
        });

        return ['pinned' => true];
    }

    public function unpin(Request $request, Comment $comment): array
    {
        $this->ensureCreator($request, $comment);
        $comment->update(['is_pinned' => false]);

        return ['pinned' => false];
    }

    private function ensureCreator(Request $request, Comment $comment): void
    {
        if ($request->user()->id !== $comment->video->user_id) {
            throw ApiException::forbidden('Only the creator can pin comments.');
        }
    }

    private function video(string $id, ?User $viewer): Video
    {
        return app(VideoController::class)->findViewable($id, $viewer);
    }

    private function page(Request $request, Video $video, HasMany $query): array
    {
        $state = Cursor::decode($request->query('cursor'));
        $page = $query->with(['user', 'replyTo'])->cursorPaginate(20, ['*'], 'cursor', $state ? new PageCursor($state) : null);
        $comments = $page->getCollection()->each->setRelation('video', $video);
        $this->context->primeComments($comments);

        return ['data' => CommentResource::collection($comments), 'next_cursor' => Cursor::encode($page->nextCursor()?->toArray())];
    }
}
