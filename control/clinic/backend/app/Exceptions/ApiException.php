<?php

namespace App\Exceptions;

use App\Http\Responses\ApiResponse;
use Exception;
use Illuminate\Http\JsonResponse;

class ApiException extends Exception
{
    public function __construct(public readonly string $errorCode, string $message, public readonly int $status = 422)
    {
        parent::__construct($message);
    }

    public static function slotTaken(): self
    {
        return new self('slot_taken', 'This time has just been booked by someone else.', 409);
    }

    public static function slotUnavailable(): self
    {
        return new self('slot_unavailable', 'This time is no longer available.', 422);
    }

    public static function tooManyBookings(int $max): self
    {
        return new self('too_many_bookings', "You can have at most {$max} upcoming appointments.", 409);
    }

    public static function tooLateToCancel(int $hours): self
    {
        return new self('too_late_to_cancel', "Appointments can only be cancelled up to {$hours} hours before they start.", 422);
    }

    public static function notCancellable(): self
    {
        return new self('not_cancellable', 'Only booked appointments can be cancelled.', 422);
    }

    public function render(): JsonResponse
    {
        return ApiResponse::error($this->errorCode, $this->getMessage(), $this->status);
    }
}
