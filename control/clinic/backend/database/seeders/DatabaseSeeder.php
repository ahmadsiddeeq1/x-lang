<?php

namespace Database\Seeders;

use App\Enums\Role;
use App\Enums\Specialty;
use App\Models\Doctor;
use App\Models\User;
use Illuminate\Database\Seeder;
use Illuminate\Support\Str;

class DatabaseSeeder extends Seeder
{
    public function run(): void
    {
        $email = env('ADMIN_EMAIL', 'admin@clinic.test');
        $password = env('ADMIN_PASSWORD') ?: Str::password(16);

        $admin = User::firstOrCreate(['email' => $email], [
            'name' => 'Clinic admin',
            'password' => $password,
            'role' => Role::Staff,
        ]);

        if ($admin->wasRecentlyCreated) {
            $this->command->info("Staff account: {$email} / {$password}");
        }

        if (! app()->isLocal()) {
            return;
        }

        $names = ['Ali Hassan', 'Sara Kareem', 'Omar Jabbar', 'Noor Saleh', 'Zainab Fadhil'];

        foreach (Specialty::cases() as $index => $specialty) {
            $doctor = Doctor::firstOrCreate(['name' => 'Dr. '.$names[$index]], [
                'specialty' => $specialty,
                'fee' => 25000,
                'bio' => "{$specialty->getLabel()} specialist with over ten years of experience in Baghdad.",
            ]);

            foreach (range(1, 7) as $day) {
                foreach (range(0, 5) as $slot) {
                    $doctor->slots()->firstOrCreate(['starts_at' => today()->addDays($day)->setTime(16, 0)->addMinutes(20 * $slot)]);
                }
            }
        }
    }
}
