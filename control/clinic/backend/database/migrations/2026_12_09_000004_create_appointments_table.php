<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('appointments', function (Blueprint $table) {
            $table->id();
            $table->foreignId('user_id')->constrained()->cascadeOnDelete();
            $table->foreignId('slot_id')->constrained()->cascadeOnDelete();
            $table->string('status', 20)->default('booked');
            $table->string('note', 300)->nullable();
            $table->timestamp('cancelled_at')->nullable();
            $table->unsignedBigInteger('booked_slot_id')->nullable()->storedAs("if(status = 'booked', slot_id, null)")->unique();
            $table->timestamps();

            $table->index(['user_id', 'status']);
            $table->index(['slot_id', 'status']);
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('appointments');
    }
};
