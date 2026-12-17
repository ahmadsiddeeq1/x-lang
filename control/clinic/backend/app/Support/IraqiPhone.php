<?php

namespace App\Support;

class IraqiPhone
{
    public const REGEX = '/^\+9647[3-9]\d{8}$/';

    public static function normalize(?string $phone): ?string
    {
        if (blank($phone)) {
            return null;
        }

        $digits = preg_replace('/[\s\-().]/', '', $phone);

        return preg_match('/^(?:\+964|00964|964|0)?(7[3-9]\d{8})$/', $digits, $match)
            ? '+964'.$match[1]
            : $digits;
    }
}
