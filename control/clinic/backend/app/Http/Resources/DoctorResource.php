<?php

namespace App\Http\Resources;

use Illuminate\Http\Request;
use Illuminate\Http\Resources\Json\JsonResource;

class DoctorResource extends JsonResource
{
    public function toArray(Request $request): array
    {
        return [
            'id' => $this->id,
            'name' => $this->name,
            'specialty' => $this->specialty->value,
            'specialty_label' => $this->specialty->getLabel(),
            'photo_url' => $this->photoUrl(),
            'fee' => $this->fee,
            'bio' => $this->when($this->relationLoaded('slots'), $this->bio),
            'slots' => SlotResource::collection($this->whenLoaded('slots')),
        ];
    }
}
