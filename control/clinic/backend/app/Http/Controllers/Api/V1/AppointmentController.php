<?php

namespace App\Http\Controllers\Api\V1;

use App\Enums\AppointmentStatus;
use App\Http\Controllers\Controller;
use App\Http\Requests\Api\V1\BookAppointmentRequest;
use App\Http\Resources\AppointmentResource;
use App\Http\Responses\ApiResponse;
use App\Models\Slot;
use App\Services\BookingService;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;

class AppointmentController extends Controller
{
    public function __construct(private readonly BookingService $bookings) {}

    public function index(Request $request): JsonResponse
    {
        $filters = $request->validate([
            'status' => ['nullable', Rule::enum(AppointmentStatus::class)],
            'per_page' => ['nullable', 'integer', 'between:1,50'],
        ]);

        $appointments = $request->user()->appointments()
            ->with('slot.doctor')
            ->when($filters['status'] ?? null, fn ($query, $status) => $query->where('status', $status))
            ->orderByDesc(Slot::select('starts_at')->whereColumn('slots.id', 'appointments.slot_id'))
            ->paginate($filters['per_page'] ?? 20)
            ->withQueryString();

        return ApiResponse::paginated(AppointmentResource::collection($appointments));
    }

    public function store(BookAppointmentRequest $request): JsonResponse
    {
        $appointment = $this->bookings->book($request->user(), $request->integer('slot_id'), $request->validated('note'));

        return ApiResponse::success(AppointmentResource::make($appointment), 'Booked.', 201);
    }

    public function cancel(Request $request, int $appointment): JsonResponse
    {
        $appointment = $request->user()->appointments()->with('slot.doctor')->findOrFail($appointment);

        return ApiResponse::success(AppointmentResource::make($this->bookings->cancel($appointment)), 'Appointment cancelled.');
    }
}
