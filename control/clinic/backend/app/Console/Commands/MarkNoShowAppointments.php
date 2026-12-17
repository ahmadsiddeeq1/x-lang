<?php

namespace App\Console\Commands;

use App\Enums\AppointmentStatus;
use App\Models\Appointment;
use Illuminate\Console\Command;

class MarkNoShowAppointments extends Command
{
    protected $signature = 'appointments:mark-no-show';

    protected $description = 'Mark booked appointments that started more than 24 hours ago as no-show';

    public function handle(): int
    {
        $count = Appointment::where('status', AppointmentStatus::Booked)
            ->whereHas('slot', fn ($query) => $query->where('starts_at', '<', now()->subDay()))
            ->update(['status' => AppointmentStatus::NoShow]);

        $this->info("Marked {$count} appointment(s) as no-show.");

        return self::SUCCESS;
    }
}
