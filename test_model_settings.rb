# frozen_string_literal: true

# Self-contained tests for model_settings.rb (Ruby 2.6 stdlib only).
# Run: ruby test_model_settings.rb
require 'json'
require 'tmpdir'
require_relative 'model_settings'

class AssertionFailed < StandardError; end

RESULTS = { run: 0, failed: 0 }
SECRET = 'fixture-private-marker'

def assert(condition, message = 'assertion failed')
  raise AssertionFailed, message unless condition
end

def assert_equal(expected, actual)
  assert(expected == actual, "expected #{expected.inspect}, got #{actual.inspect}")
end

def assert_settings_error
  yield
  raise AssertionFailed, 'expected ModelSettings::Error'
rescue ModelSettings::Error => e
  assert(!e.message.include?(SECRET), 'error message exposed fixture data')
  assert(e.cause.nil?, 'settings error retained an underlying exception')
  e
end

def check(name)
  RESULTS[:run] += 1
  yield
  puts "ok - #{name}"
rescue StandardError => e
  RESULTS[:failed] += 1
  puts "FAIL - #{name}: #{e.class}: #{e.message}"
end

def with_file(content)
  Dir.mktmpdir do |dir|
    path = File.join(dir, 'models.json')
    File.binwrite(path, content)
    yield path
  end
end

def load_text(content)
  with_file(content) { |path| ModelSettings.load(path) }
end

def expect_rejected(content)
  with_file(content) { |path| assert_settings_error { ModelSettings.load(path) } }
end

def expected_default(profile)
  Array.new(4) { ['default', { 'economy' => 'low', 'balanced' => 'medium', 'deep' => 'high' }[profile]] }
end

check 'missing file returns defaults' do
  Dir.mktmpdir do |dir|
    settings = ModelSettings.load(File.join(dir, 'absent.json'))
    assert_equal %w[economy balanced deep], settings.keys
    settings.each do |profile, agents|
      assert_equal %w[AUTO AUTO AUTO AUTO], agents.delete("providers")
      assert_equal %w[CLAUDE CODEX ANTIGRAVITY], agents.keys
      agents.each_value { |stages| assert_equal expected_default(profile), stages }
    end
  end
end

check 'each load returns a fresh structure' do
  Dir.mktmpdir do |dir|
    path = File.join(dir, 'absent.json')
    first = ModelSettings.load(path)
    first['deep']['CLAUDE'][0][0] << '-mutated'
    first['deep']['CLAUDE'] << %w[x low]
    second = ModelSettings.load(path)
    assert_equal expected_default('deep'), second['deep']['CLAUDE']
  end
end

check 'single pair applies to all four stages and leaves others untouched' do
  settings = load_text('{ "balanced": {"CLAUDE": ["opus","medium"]} }')
  assert_equal Array.new(4) { %w[opus medium] }, settings['balanced']['CLAUDE']
  stages = settings['balanced']['CLAUDE']
  assert(!stages[0].equal?(stages[1]), 'stage pairs must be distinct objects')
  stages[0][0] << '-changed'
  stages[0][1] << '-changed'
  assert_equal %w[opus medium], stages[1]
  assert_equal expected_default('balanced'), settings['balanced']['CODEX']
  assert_equal expected_default('economy'), settings['economy']['CLAUDE']
  assert_equal expected_default('deep'), settings['deep']['ANTIGRAVITY']
end

check 'four pairs are accepted in order' do
  pairs = [%w[haiku low], %w[sonnet medium], %w[opus high], %w[gpt-5-codex xhigh]]
  settings = load_text(JSON.generate('deep' => { 'CODEX' => pairs }))
  assert_equal pairs, settings['deep']['CODEX']
end

check 'multiple profiles and agents can be overridden' do
  settings = load_text(JSON.generate(
    'economy' => { 'ANTIGRAVITY' => ['gemini-2.5-flash', 'minimal'] },
    'deep' => { 'CLAUDE' => %w[opus max] }
  ))
  assert_equal Array.new(4) { ['gemini-2.5-flash', 'minimal'] }, settings['economy']['ANTIGRAVITY']
  assert_equal Array.new(4) { %w[opus max] }, settings['deep']['CLAUDE']
end

check 'file of exactly 64 KiB is accepted' do
  base = '{"balanced":{"CLAUDE":["opus","medium"]}}'
  settings = load_text(base + (' ' * (65_536 - base.bytesize)))
  assert_equal Array.new(4) { %w[opus medium] }, settings['balanced']['CLAUDE']
end

check 'file larger than 64 KiB is rejected' do
  base = '{"balanced":{"CLAUDE":["opus","medium"]}}'
  expect_rejected(base + (' ' * (65_537 - base.bytesize)))
end

check 'invalid JSON is rejected without echoing content' do
  error = expect_rejected("{\"balanced\": #{SECRET}")
  assert_equal 'settings file is not valid JSON', error.message
end

check 'empty and whitespace-only files are rejected' do
  expect_rejected('')
  expect_rejected("  \n\t")
end

check 'non-object roots and empty objects are rejected' do
  ['[]', '"x"', '1', 'null', '{}', '{"balanced":{}}', '{"balanced":null}', '{"balanced":[]}'].each do |text|
    expect_rejected(text)
  end
end

check 'unknown profile key is rejected without echoing it' do
  error = expect_rejected(JSON.generate(SECRET => { 'CLAUDE' => %w[opus low] }))
  assert(!error.message.include?(SECRET), 'profile key leaked')
  expect_rejected(JSON.generate('Balanced' => { 'CLAUDE' => %w[opus low] }))
end

check 'unknown agent key is rejected without echoing it' do
  expect_rejected(JSON.generate('balanced' => { SECRET => %w[opus low] }))
  expect_rejected(JSON.generate('balanced' => { 'claude' => %w[opus low] }))
end

check 'invalid model names are rejected without echoing them' do
  ['', ' opus', "opus\n", 'opus; rm -rf /', "#{SECRET} x", 'a/b', '-opus', 'x' * 65].each do |model|
    expect_rejected(JSON.generate('balanced' => { 'CLAUDE' => [model, 'low'] }))
  end
end

check 'unknown efforts are rejected without echoing them' do
  ['', 'HIGH', 'ultra', SECRET].each do |effort|
    expect_rejected(JSON.generate('balanced' => { 'CLAUDE' => ['opus', effort] }))
  end
end

check 'malformed agent values are rejected' do
  [
    [],
    nil,
    'opus',
    ['opus'],
    ['opus', 'low', 'extra'],
    ['opus', nil],
    [nil, 'low'],
    [1, 'low'],
    [%w[opus low], %w[opus low]],
    Array.new(3) { %w[opus low] },
    Array.new(5) { %w[opus low] },
    [%w[opus low], %w[opus low], %w[opus low], 'opus'],
    [%w[opus low], %w[opus low], %w[opus low], %w[opus bogus]]
  ].each do |value|
    expect_rejected(JSON.generate('economy' => { 'CODEX' => value }))
  end
end

check 'directory path is rejected' do
  Dir.mktmpdir do |dir|
    assert_settings_error { ModelSettings.load(dir) }
  end
end

check 'invalid path component is rejected without exposing the path' do
  with_file('') do |path|
    assert_settings_error { ModelSettings.load(File.join(path, SECRET)) }
  end
end

check 'invalid UTF-8 is rejected' do
  expect_rejected("{\"balanced\":{\"CLAUDE\":[\"op\xFFus\",\"low\"]}}".b)
end

puts "#{RESULTS[:run]} checks, #{RESULTS[:failed]} failed"
exit(RESULTS[:failed].zero? ? 0 : 1)
