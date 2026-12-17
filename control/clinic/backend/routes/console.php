use Illuminate\Support\Facades\Schedule;

Schedule::command('appointments:mark-no-show')->hourly()->withoutOverlapping();
Schedule::command('sanctum:prune-expired --hours=24')->daily();
