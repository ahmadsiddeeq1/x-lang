use App\Http\Controllers\Api\V1\CommentController;

Route::get('videos/{id}/comments', [CommentController::class, 'index']);
Route::get('comments/{comment}/replies', [CommentController::class, 'replies']);

Route::middleware('auth:sanctum')->group(function () {
    Route::post('videos/{id}/comments', [CommentController::class, 'store'])->middleware(['terms', 'throttle:comments']);
    Route::delete('comments/{comment}', [CommentController::class, 'destroy']);
    Route::put('comments/{comment}/thunder', [CommentController::class, 'thunder'])->middleware('throttle:reactions');
    Route::delete('comments/{comment}/thunder', [CommentController::class, 'unthunder']);
    Route::put('comments/{comment}/pin', [CommentController::class, 'pin']);
    Route::delete('comments/{comment}/pin', [CommentController::class, 'unpin']);
});
