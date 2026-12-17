<?php

namespace App\Filament\Resources\Appointments;

use App\Enums\AppointmentStatus;
use App\Filament\Resources\Appointments\Pages\ListAppointments;
use App\Models\Appointment;
use App\Models\Doctor;
use BackedEnum;
use Filament\Actions\BulkAction;
use Filament\Notifications\Notification;
use Filament\Resources\Resource;
use Filament\Support\Icons\Heroicon;
use Filament\Tables\Columns\TextColumn;
use Filament\Tables\Filters\SelectFilter;
use Filament\Tables\Table;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Collection;

class AppointmentResource extends Resource
{
    protected static ?string $model = Appointment::class;

    protected static string|BackedEnum|null $navigationIcon = Heroicon::OutlinedCalendarDays;

    protected static ?int $navigationSort = 2;

    public static function canCreate(): bool
    {
        return false;
    }

    public static function table(Table $table): Table
    {
        return $table
            ->modifyQueryUsing(fn (Builder $query) => $query->with(['patient', 'slot.doctor']))
            ->columns([
                TextColumn::make('patient.name')->label('Patient')->searchable(),
                TextColumn::make('patient.phone')->label('Phone')->searchable(),
                TextColumn::make('slot.doctor.name')->label('Doctor'),
                TextColumn::make('slot.starts_at')->label('Start time')->dateTime('D, d M Y H:i')->sortable(),
                TextColumn::make('status')->badge(),
                TextColumn::make('note')->limit(40)->toggleable(isToggledHiddenByDefault: true),
            ])
            ->defaultSort('slot.starts_at', 'desc')
            ->filters([
                SelectFilter::make('status')->options(AppointmentStatus::class),
                SelectFilter::make('doctor')
                    ->options(fn () => Doctor::orderBy('name')->pluck('name', 'id'))
                    ->searchable()
                    ->query(fn (Builder $query, array $data) => $query->when(
                        $data['value'] ?? null,
                        fn (Builder $query, $doctorId) => $query->whereRelation('slot', 'doctor_id', $doctorId),
                    )),
            ])
            ->toolbarActions([
                BulkAction::make('markCompleted')
                    ->label('Mark completed')
                    ->icon(Heroicon::OutlinedCheckCircle)
                    ->color('success')
                    ->requiresConfirmation()
                    ->deselectRecordsAfterCompletion()
                    ->action(function (Collection $records) {
                        $count = Appointment::whereKey($records->modelKeys())
                            ->where('status', AppointmentStatus::Booked)
                            ->update(['status' => AppointmentStatus::Completed]);

                        Notification::make()->title("{$count} appointment(s) marked completed")->success()->send();
                    }),
            ]);
    }

    public static function getPages(): array
    {
        return ['index' => ListAppointments::route('/')];
    }
}
