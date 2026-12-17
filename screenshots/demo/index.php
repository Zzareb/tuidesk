<?php
namespace App;

function greet(string $who): string {
    $time = date('H:i');
    return "Hello, {$who} ({$time})"; // say hi
}

echo greet($_GET['name'] ?? 'world');
