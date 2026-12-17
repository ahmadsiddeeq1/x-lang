use App\Http\Middleware\EnsureUserIsActive;
use App\Http\Responses\ApiResponse;
use Illuminate\Auth\AuthenticationException;
use Illuminate\Http\Request;
use Illuminate\Support\Str;
use Illuminate\Validation\ValidationException;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\HttpKernel\Exception\HttpExceptionInterface;

    ->withMiddleware(function (Middleware $middleware): void {
        $middleware->alias(['active' => EnsureUserIsActive::class]);
    })
    ->withExceptions(function (Exceptions $exceptions): void {
        $exceptions->shouldRenderJsonWhen(fn (Request $request) => $request->is('api/*') || $request->expectsJson());

        $exceptions->render(fn (ValidationException $e, Request $request) => $request->is('api/*')
            ? ApiResponse::error('validation_failed', $e->getMessage(), 422, $e->errors())
            : null);

        $exceptions->render(fn (AuthenticationException $e, Request $request) => $request->is('api/*')
            ? ApiResponse::error('unauthenticated', 'Please sign in to continue.', 401)
            : null);

        $exceptions->render(function (HttpExceptionInterface $e, Request $request) {
            if (! $request->is('api/*')) {
                return null;
            }

            $text = Response::$statusTexts[$e->getStatusCode()] ?? 'Error';

            return ApiResponse::error(Str::snake($text), $text.'.', $e->getStatusCode())->withHeaders($e->getHeaders());
        });

        $exceptions->render(fn (Throwable $e, Request $request) => $request->is('api/*') && ! config('app.debug')
            ? ApiResponse::error('server_error', 'Something went wrong. Please try again.', 500)
            : null);
    })
