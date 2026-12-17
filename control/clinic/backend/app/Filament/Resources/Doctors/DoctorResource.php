<?php

namespace App\Filament\Resources\Doctors;

use App\Enums\AppointmentStatus;
use App\Enums\Specialty;
use App\Filament\Resources\Doctors\Pages\CreateDoctor;
use App\Filament\Resources\Doctors\Pages\EditDoctor;
use App\Filament\Resources\Doctors\Pages\ListDoctors;
use App\Filament\Resources\Doctors\RelationManagers\SlotsRelationManager;
use App\Models\Doctor;
use BackedEnum;
use Filament\Actions\EditAction;
use Filament\Forms\Components\FileUpload;
use Filament\Forms\Components\Select;
use Filament\Forms\Components\Textarea;
use Filament\Forms\Components\TextInput;
use Filament\Forms\Components\Toggle;
use Filament\Resources\Resource;
use Filament\Schemas\Schema;
use Filament\Support\Icons\Heroicon;
use Filament\Tables\Columns\ImageColumn;
use Filament\Tables\Columns\TextColumn;
use Filament\Tables\Columns\ToggleColumn;
use Filament\Tables\Filters\SelectFilter;
use Filament\Tables\Filters\TernaryFilter;
use Filament\Tables\Table;
use Illuminate\Database\Eloquent\Builder;

class DoctorResource extends Resource
{
    protected static ?string $model = Doctor::class;

    protected static string|BackedEnum|null $navigationIcon = Heroicon::OutlinedUserGroup;

    protected static ?string $recordTitleAttribute = 'name';

    protected static ?int $navigationSort = 1;

    public static function form(Schema $schema): Schema
    {
        return $schema->components([
            TextInput::make('name')->required()->maxLength(255),
            Select::make('specialty')->options(Specialty::class)->required(),
            FileUpload::make('photo')->image()->avatar()->disk('public')->directory('doctors')->maxSize(2048),
            TextInput::make('fee')->label('Consultation fee')->required()->integer()->minValue(0)->default(0)->suffix('IQD'),
            Textarea::make('bio')->maxLength(1000)->rows(4)->columnSpanFull(),
            Toggle::make('is_active')->label('Active')->default(true),
        ]);
    }

    public static function table(Table $table): Table
    {
        return $table
            ->columns([
                ImageColumn::make('photo')->disk('public')->circular(),
                TextColumn::make('name')->searchable()->sortable(),
                TextColumn::make('specialty')->badge(),
                TextColumn::make('fee')->numeric()->suffix(' IQD')->sortable(),
                ToggleColumn::make('is_active')->label('Active'),
                TextColumn::make('appointments_count')->label('Upcoming bookings')->counts([
                    'appointments' => fn (Builder $query) => $query
                        ->where('appointments.status', AppointmentStatus::Booked)
                        ->where('slots.starts_at', '>', now()),
                ]),
            ])
            ->filters([
                SelectFilter::make('specialty')->options(Specialty::class),
                TernaryFilter::make('is_active')->label('Active'),
            ])
            ->recordActions([EditAction::make()])
            ->defaultSort('name');
    }

    public static function getRelations(): array
    {
        return [SlotsRelationManager::class];
    }

    public static function getPages(): array
    {
        return [
            'index' => ListDoctors::route('/'),
            'create' => CreateDoctor::route('/create'),
            'edit' => EditDoctor::route('/{record}/edit'),
        ];
    }
}
