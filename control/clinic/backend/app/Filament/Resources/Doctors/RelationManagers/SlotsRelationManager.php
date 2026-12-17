<?php

namespace App\Filament\Resources\Doctors\RelationManagers;

use App\Enums\AppointmentStatus;
use App\Models\Slot;
use Filament\Actions\CreateAction;
use Filament\Actions\DeleteAction;
use Filament\Actions\EditAction;
use Filament\Forms\Components\DateTimePicker;
use Filament\Forms\Components\TextInput;
use Filament\Resources\RelationManagers\RelationManager;
use Filament\Schemas\Schema;
use Filament\Tables\Columns\IconColumn;
use Filament\Tables\Columns\TextColumn;
use Filament\Tables\Filters\Filter;
use Filament\Tables\Table;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Validation\Rules\Unique;

class SlotsRelationManager extends RelationManager
{
    protected static string $relationship = 'slots';

    public function form(Schema $schema): Schema
    {
        return $schema->components([
            DateTimePicker::make('starts_at')
                ->label('Start time')
                ->required()
                ->seconds(false)
                ->unique(ignoreRecord: true, modifyRuleUsing: fn (Unique $rule) => $rule->where('doctor_id', $this->getOwnerRecord()->getKey()))
                ->validationMessages(['unique' => 'This doctor already has a slot starting at this time.']),
            TextInput::make('duration_minutes')
                ->label('Length (minutes)')
                ->required()
                ->integer()
                ->minValue(10)
                ->maxValue(120)
                ->default(20),
        ]);
    }

    public function table(Table $table): Table
    {
        return $table
            ->modifyQueryUsing(fn (Builder $query) => $query->withExists([
                'appointments as is_booked' => fn (Builder $query) => $query->where('status', AppointmentStatus::Booked),
            ]))
            ->columns([
                TextColumn::make('starts_at')->label('Start time')->dateTime('D, d M Y H:i')->sortable(),
                TextColumn::make('duration_minutes')->label('Length')->suffix(' min'),
                IconColumn::make('is_booked')->label('Booked')->boolean(),
            ])
            ->defaultSort('starts_at')
            ->filters([
                Filter::make('upcoming')->query(fn (Builder $query) => $query->where('starts_at', '>', now()))->default(),
            ])
            ->headerActions([CreateAction::make()])
            ->recordActions([
                EditAction::make(),
                DeleteAction::make()->hidden(fn (Slot $record) => (bool) $record->is_booked),
            ]);
    }
}
