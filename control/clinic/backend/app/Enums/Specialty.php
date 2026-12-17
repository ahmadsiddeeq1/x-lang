<?php

namespace App\Enums;

use Filament\Support\Contracts\HasLabel;

enum Specialty: string implements HasLabel
{
    case GeneralPractice = 'general_practice';
    case Pediatrics = 'pediatrics';
    case Dentistry = 'dentistry';
    case Dermatology = 'dermatology';
    case Cardiology = 'cardiology';

    public function getLabel(): string
    {
        return match ($this) {
            self::GeneralPractice => 'General practice',
            default => ucfirst($this->value),
        };
    }
}
