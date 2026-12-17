<?php

namespace App\Http\Resources;

use App\Support\ViewerContext;
use Illuminate\Http\Request;
use Illuminate\Http\Resources\Json\JsonResource;

class CommentResource extends JsonResource
{
    public function toArray(Request $request): array
    {
        $context = app(ViewerContext::class);
        $viewerId = $context->user()?->id;
        $creatorId = $this->video->user_id;
        $isAuthor = $viewerId === $this->user_id;
        $isCreator = $viewerId === $creatorId;

        return [
            'id' => $this->id,
            'video_id' => $this->video_id,
            'parent_id' => $this->parent_id,
            'body' => $this->body,
            'status' => $this->when($isAuthor || $isCreator, $this->status),
            'author' => new UserResource($this->user),
            'reply_to' => $this->when($this->replyTo && ! $this->replyTo->isGone(), fn () => [
                'id' => $this->replyTo->id,
                'username' => $this->replyTo->username,
            ]),
            'thunders_count' => $this->thunders_count,
            'replies_count' => $this->replies_count,
            'is_pinned' => $this->is_pinned,
            'creator_liked' => $this->creator_liked,
            'by_creator' => $this->user_id === $creatorId,
            'thundered' => $context->thunderedComment($this->id),
            'can_delete' => $isAuthor || $isCreator,
            'can_pin' => $isCreator && ! $this->parent_id,
            'created_at' => $this->created_at,
        ];
    }
}
