<?php

namespace App\Models;

use App\Enums\AppointmentStatus;
use App\Enums\Role;
use App\Support\IraqiPhone;
use Filament\Models\Contracts\FilamentUser;
use Filament\Panel;
use Illuminate\Database\Eloquent\Casts\Attribute;
use Illuminate\Database\Eloquent\Factories\HasFactory;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Foundation\Auth\User as Authenticatable;
use Illuminate\Notifications\Notifiable;
use Laravel\Sanctum\HasApiTokens;

class User extends Authenticatable implements FilamentUser
{
    use HasApiTokens, HasFactory, Notifiable;

    protected $fillable = ['name', 'phone', 'email', 'password', 'role', 'is_active', 'last_login_at'];

    protected $hidden = ['password', 'remember_token'];

    protected $attributes = ['role' => 'patient', 'is_active' => true];

    protected function casts(): array
    {
        return [
            'password' => 'hashed',
            'role' => Role::class,
            'is_active' => 'boolean',
            'last_login_at' => 'datetime',
        ];
    }

    protected static function booted(): void
    {
        static::updated(function (User $user) {
            if ($user->wasChanged('is_active') && ! $user->is_active) {
                $user->tokens()->delete();
            }
        });
    }

    protected function phone(): Attribute
    {
        return Attribute::set(fn (?string $value) => IraqiPhone::normalize($value));
    }

    public function appointments(): HasMany
    {
        return $this->hasMany(Appointment::class);
    }

    public function upcomingBookingsCount(): int
    {
        return $this->appointments()
            ->where('status', AppointmentStatus::Booked)
            ->whereHas('slot', fn ($query) => $query->where('starts_at', '>', now()))
            ->count();
    }

    public function isStaff(): bool
    {
        return $this->role === Role::Staff;
    }

    public function canAccessPanel(Panel $panel): bool
    {
        return $this->isStaff() && $this->is_active;
    }
}
