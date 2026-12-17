<?php

namespace App\Services;

use App\Enums\AppointmentStatus;
use App\Exceptions\ApiException;
use App\Models\Appointment;
use App\Models\Slot;
use App\Models\User;
use Illuminate\Database\UniqueConstraintViolationException;
use Illuminate\Support\Facades\DB;

class BookingService
{
    public const MAX_UPCOMING_BOOKINGS = 3;

    public function book(User $patient, int $slotId, ?string $note): Appointment
    {
        try {
            $appointment = DB::transaction(function () use ($patient, $slotId, $note) {
                User::whereKey($patient->getKey())->lockForUpdate()->first();
                $slot = Slot::with('doctor')->lockForUpdate()->findOrFail($slotId);

                if (! $slot->doctor->is_active || ! $slot->starts_at->isFuture()) {
                    throw ApiException::slotUnavailable();
                }

                if ($slot->isBooked()) {
                    throw ApiException::slotTaken();
                }

                if ($patient->upcomingBookingsCount() >= self::MAX_UPCOMING_BOOKINGS) {
                    throw ApiException::tooManyBookings(self::MAX_UPCOMING_BOOKINGS);
                }

                return $patient->appointments()->create(['slot_id' => $slot->getKey(), 'note' => $note]);
            });
        } catch (UniqueConstraintViolationException) {
            throw ApiException::slotTaken();
        }

        return $appointment->load('slot.doctor');
    }

    public function cancel(Appointment $appointment): Appointment
    {
        if ($appointment->status !== AppointmentStatus::Booked) {
            throw ApiException::notCancellable();
        }

        if (! $appointment->isCancellableInTime()) {
            throw ApiException::tooLateToCancel(Appointment::CANCEL_CUTOFF_HOURS);
        }

        $appointment->update(['status' => AppointmentStatus::Cancelled, 'cancelled_at' => now()]);

        return $appointment;
    }
}
