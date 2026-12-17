<?php

namespace App\Http\Controllers\Api\V1;

use App\Enums\Specialty;
use App\Http\Controllers\Controller;
use App\Http\Resources\DoctorResource;
use App\Http\Responses\ApiResponse;
use App\Models\Doctor;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;

class DoctorController extends Controller
{
    public const BOOKING_WINDOW_DAYS = 14;

    public function index(Request $request): JsonResponse
    {
        $filters = $request->validate([
            'search' => ['nullable', 'string', 'max:80'],
            'specialty' => ['nullable', Rule::enum(Specialty::class)],
            'per_page' => ['nullable', 'integer', 'between:1,50'],
        ]);

        $doctors = Doctor::active()
            ->when($filters['search'] ?? null, fn ($query, $search) => $query->where('name', 'like', "%{$search}%"))
            ->when($filters['specialty'] ?? null, fn ($query, $specialty) => $query->where('specialty', $specialty))
            ->orderBy('name')
            ->paginate($filters['per_page'] ?? 20)
            ->withQueryString();

        return ApiResponse::paginated(DoctorResource::collection($doctors));
    }

    public function show(Doctor $doctor): JsonResponse
    {
        abort_unless($doctor->is_active, 404);

        $doctor->load(['slots' => fn ($query) => $query->free()->upcoming()
            ->where('starts_at', '<=', now()->addDays(self::BOOKING_WINDOW_DAYS))
            ->orderBy('starts_at')]);

        return ApiResponse::success(DoctorResource::make($doctor));
    }
}
