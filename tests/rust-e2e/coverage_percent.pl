#!/usr/bin/env perl

use strict;
use warnings;

use Devel::Cover::DB;

my ($database) = @ARGV;
die "Usage: $0 COVERAGE_DATABASE\n"
  unless @ARGV == 1 && defined $database;

my $database_handle = Devel::Cover::DB->new(db => $database);
$database_handle->merge_runs;
my $coverage = $database_handle->cover;
my @files = grep { m{/src/usr/bin/rpimonitord\z} } keys %$coverage;
die "No rpimonitord coverage data found in $database\n" unless @files == 1;

my $statements = $coverage->{$files[0]}{statement};
die "No statement coverage data found for rpimonitord\n" unless $statements && %$statements;

my %lines;
for my $line (keys %$statements) {
    next unless $line =~ /^\d+$/ && $line > 0;
    my $hits = 0;
    $hits += $_->covered for @{ $statements->{$line} };
    $lines{$line} = $hits;
}
die "No executable lines found for rpimonitord\n" unless %lines;

my $covered = grep { $lines{$_} > 0 } keys %lines;
my $valid = scalar keys %lines;
printf "%.2f\n", 100 * $covered / $valid;
