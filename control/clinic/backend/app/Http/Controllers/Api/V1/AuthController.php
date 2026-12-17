<?php

namespace App\Http\Controllers\Api\V1;

use App\Enums\Role;
use App\Exceptions\ApiException;
use App\Http\Controllers\Controller;
use App\Http\Requests\Api\V1\LoginRequest;
use App\Http\Requests\Api\V1\RegisterRequest;
use App\Http\Resources\UserResource;
use App\Http\Responses\ApiResponse;
use App\Models\User;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Hash;

class AuthController extends Controller
{
    public const TOKEN_DAYS = 90;

    public function register(RegisterRequest $request): JsonResponse
    {
        $user = User::create([
            ...$request->safe()->only(['name', 'phone', 'password']),
            'role' => Role::Patient,
            'last_login_at' => now(),
        ]);

        return ApiResponse::success($this->issueToken($user, $request->validated('device_name')), 'Account created.', 201);
    }

    public function login(LoginRequest $request): JsonResponse
    {
        $user = User::where('phone', $request->validated('phone'))->where('role', Role::Patient)->first();

        if (! $user || ! Hash::check($request->validated('password'), $user->password)) {
            throw new ApiException('invalid_credentials', 'The phone number or password is incorrect.', 422);
        }

        if (! $user->is_active) {
            throw new ApiException('account_inactive', 'Your account has been deactivated.', 403);
        }

        $user->forceFill(['last_login_at' => now()])->save();

        return ApiResponse::success($this->issueToken($user, $request->validated('device_name')), 'Signed in.');
    }

    public function logout(Request $request): JsonResponse
    {
        $request->user()->currentAccessToken()->delete();

        return ApiResponse::success(null, 'Signed out.');
    }

    public function me(Request $request): JsonResponse
    {
        return ApiResponse::success(UserResource::make($request->user()));
    }

    private function issueToken(User $user, string $deviceName): array
    {
        $expiresAt = now()->addDays(self::TOKEN_DAYS);

        return [
            'token' => $user->createToken($deviceName, ['*'], $expiresAt)->plainTextToken,
            'token_type' => 'Bearer',
            'expires_at' => $expiresAt->toIso8601String(),
            'user' => UserResource::make($user),
        ];
    }
}
