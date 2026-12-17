<?php

namespace App\Http\Resources;

use Illuminate\Http\Request;
use Illuminate\Http\Resources\Json\JsonResource;

class AppointmentResource extends JsonResource
{
    public function toArray(Request $request): array
    {
        return [
            'id' => $this->id,
            'status' => $this->status->value,
            'status_label' => $this->status->getLabel(),
            'note' => $this->note,
            'starts_at' => $this->slot->starts_at->toIso8601String(),
            'duration_minutes' => $this->slot->duration_minutes,
            'doctor' => DoctorResource::make($this->slot->doctor),
            'can_cancel' => $this->canBeCancelled(),
            'cancelled_at' => $this->cancelled_at?->toIso8601String(),
        ];
    }
}
