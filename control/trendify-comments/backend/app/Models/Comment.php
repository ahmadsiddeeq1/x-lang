<?php

namespace App\Models;

use App\Services\Relationships;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Concerns\HasUlids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Database\Eloquent\SoftDeletes;

class Comment extends Model
{
    use HasUlids, SoftDeletes;

    const STATUS_VISIBLE = 'visible';
    const STATUS_HELD = 'held';
    const STATUS_REMOVED = 'removed';

    protected $fillable = ['video_id', 'user_id', 'parent_id', 'reply_to_user_id', 'body', 'status', 'is_pinned'];

    protected $attributes = [
        'status' => self::STATUS_VISIBLE,
        'thunders_count' => 0,
        'replies_count' => 0,
        'is_pinned' => false,
        'creator_liked' => false,
    ];

    protected function casts(): array
    {
        return ['is_pinned' => 'boolean', 'creator_liked' => 'boolean'];
    }

    public function video(): BelongsTo
    {
        return $this->belongsTo(Video::class);
    }

    public function user(): BelongsTo
    {
        return $this->belongsTo(User::class);
    }

    public function parent(): BelongsTo
    {
        return $this->belongsTo(Comment::class, 'parent_id');
    }

    public function replies(): HasMany
    {
        return $this->hasMany(Comment::class, 'parent_id');
    }

    public function replyTo(): BelongsTo
    {
        return $this->belongsTo(User::class, 'reply_to_user_id');
    }

    public function isVisible(): bool
    {
        return $this->status === self::STATUS_VISIBLE;
    }

    public function scopeVisibleTo(Builder $query, ?User $viewer): void
    {
        $relationships = app(Relationships::class);
        $hidden = [...$relationships->blockedIds($viewer?->id), ...$relationships->mutedIds($viewer?->id)];

        $query->where(fn (Builder $q) => $q->where('status', self::STATUS_VISIBLE)
            ->when($viewer, fn (Builder $q) => $q->orWhere(fn (Builder $q) => $q->where('status', self::STATUS_HELD)->where('user_id', $viewer->id))))
            ->whereNotIn('user_id', $hidden)
            ->whereDoesntHave('user', fn (Builder $q) => $q->where('status', User::STATUS_BANNED));
    }
}
