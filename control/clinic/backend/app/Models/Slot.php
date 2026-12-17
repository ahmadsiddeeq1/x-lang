<?php

namespace App\Models;

use App\Enums\AppointmentStatus;
use Illuminate\Database\Eloquent\Attributes\Scope;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Slot extends Model
{
    protected $fillable = ['doctor_id', 'starts_at', 'duration_minutes'];

    protected $attributes = ['duration_minutes' => 20];

    protected function casts(): array
    {
        return [
            'starts_at' => 'datetime',
            'duration_minutes' => 'integer',
        ];
    }

    #[Scope]
    protected function free(Builder $query): void
    {
        $query->whereDoesntHave('appointments', fn (Builder $query) => $query->where('status', AppointmentStatus::Booked));
    }

    #[Scope]
    protected function upcoming(Builder $query): void
    {
        $query->where('starts_at', '>', now());
    }

    public function doctor(): BelongsTo
    {
        return $this->belongsTo(Doctor::class);
    }

    public function appointments(): HasMany
    {
        return $this->hasMany(Appointment::class);
    }

    public function isBooked(): bool
    {
        return $this->appointments()->where('status', AppointmentStatus::Booked)->exists();
    }
}
