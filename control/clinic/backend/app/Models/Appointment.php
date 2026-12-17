<?php

namespace App\Models;

use App\Enums\AppointmentStatus;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

class Appointment extends Model
{
    public const CANCEL_CUTOFF_HOURS = 2;

    protected $fillable = ['user_id', 'slot_id', 'status', 'note', 'cancelled_at'];

    protected $attributes = ['status' => 'booked'];

    protected function casts(): array
    {
        return [
            'status' => AppointmentStatus::class,
            'cancelled_at' => 'datetime',
        ];
    }

    public function patient(): BelongsTo
    {
        return $this->belongsTo(User::class, 'user_id');
    }

    public function slot(): BelongsTo
    {
        return $this->belongsTo(Slot::class);
    }

    public function isCancellableInTime(): bool
    {
        return now()->lte($this->slot->starts_at->copy()->subHours(self::CANCEL_CUTOFF_HOURS));
    }

    public function canBeCancelled(): bool
    {
        return $this->status === AppointmentStatus::Booked && $this->isCancellableInTime();
    }
}
