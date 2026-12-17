<?php

namespace App\Enums;

use Filament\Support\Contracts\HasColor;
use Filament\Support\Contracts\HasLabel;

enum Role: string implements HasColor, HasLabel
{
    case Patient = 'patient';
    case Staff = 'staff';

    public static function of(mixed $value): ?self
    {
        return $value instanceof self ? $value : self::tryFrom((string) $value);
    }

    public function getLabel(): string
    {
        return ucfirst($this->value);
    }

    public function getColor(): string
    {
        return $this === self::Staff ? 'primary' : 'gray';
    }
}
