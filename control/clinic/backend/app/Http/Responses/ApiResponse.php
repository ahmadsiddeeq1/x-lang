<?php

namespace App\Http\Responses;

use Illuminate\Http\JsonResponse;
use Illuminate\Http\Resources\Json\AnonymousResourceCollection;

class ApiResponse
{
    public static function success(mixed $data = null, string $message = 'OK', int $status = 200, ?array $meta = null): JsonResponse
    {
        $body = ['success' => true, 'message' => $message, 'data' => $data];

        return response()->json($meta === null ? $body : [...$body, 'meta' => $meta], $status);
    }

    public static function paginated(AnonymousResourceCollection $collection, string $message = 'OK'): JsonResponse
    {
        $paginator = $collection->resource;

        return self::success($collection->resolve(), $message, meta: [
            'pagination' => [
                'current_page' => $paginator->currentPage(),
                'last_page' => $paginator->lastPage(),
                'per_page' => $paginator->perPage(),
                'total' => $paginator->total(),
            ],
        ]);
    }

    public static function error(string $code, string $message, int $status, ?array $errors = null): JsonResponse
    {
        $body = ['success' => false, 'code' => $code, 'message' => $message];

        return response()->json($errors === null ? $body : [...$body, 'errors' => $errors], $status);
    }
}
