# frozen_string_literal: true

# Loads per-profile, per-agent model settings for LidRelay.
# Uses only the Ruby standard library (json) and is compatible with Ruby 2.6.
require 'json'

module ModelSettings
  PROFILES = %w[economy balanced deep].freeze
  AGENTS = %w[CLAUDE CODEX ANTIGRAVITY].freeze
  EFFORTS = %w[minimal low medium high xhigh max].freeze
  DEFAULT_MODEL = 'default'
  DEFAULT_EFFORTS = { 'economy' => 'low', 'balanced' => 'medium', 'deep' => 'high' }.freeze
  STAGE_COUNT = 4
  MAX_BYTES = 64 * 1024
  MODEL_PATTERN = /\A[A-Za-z0-9][A-Za-z0-9._-]{0,63}\z/.freeze

  # Raised for any rejected settings file. Messages never include file contents.
  class Error < StandardError; end

  def self.defaults
    PROFILES.each_with_object({}) do |profile, settings|
      settings[profile] = AGENTS.each_with_object({}) do |agent, agents|
        agents[agent] = Array.new(STAGE_COUNT) { [DEFAULT_MODEL.dup, DEFAULT_EFFORTS[profile].dup] }
      end
      settings[profile]['providers'] = Array.new(STAGE_COUNT, 'AUTO')
    end
  end

  def self.preferred(policy, stage, fallback)
    selected = policy.dig('providers', stage)
    AGENTS.include?(selected) ? selected : fallback
  end

  def self.load(path)
    begin
      stat = File.stat(path)
    rescue Errno::ENOENT
      return defaults
    rescue SystemCallError, IOError, ArgumentError
      raise Error, 'settings path could not be checked', cause: nil
    end
    raise Error, 'settings path is not a regular file' unless stat.file?

    apply_overrides(defaults, parse(read_limited(path)))
  end

  def self.read_limited(path)
    data = File.open(path, File::RDONLY | File::NONBLOCK) do |file|
      raise Error, 'settings path is not a regular file' unless file.stat.file?

      file.binmode.read(MAX_BYTES + 1) || String.new
    end
    raise Error, 'settings file exceeds 64 KiB' if data.bytesize > MAX_BYTES

    data.force_encoding(Encoding::UTF_8)
    raise Error, 'settings file is not valid UTF-8' unless data.valid_encoding?

    data
  rescue SystemCallError, IOError, ArgumentError
    raise Error, 'settings file could not be read', cause: nil
  end

  def self.parse(text)
    raise Error, 'settings file is empty' if text.strip.empty?

    JSON.parse(text)
  rescue JSON::ParserError, EncodingError, ArgumentError
    raise Error, 'settings file is not valid JSON', cause: nil
  end

  def self.apply_overrides(settings, overrides)
    unless overrides.is_a?(Hash) && !overrides.empty?
      raise Error, 'settings root must be a non-empty object'
    end

    overrides.each do |profile, agents|
      raise Error, 'settings contain an unknown profile key' unless PROFILES.include?(profile)
      unless agents.is_a?(Hash) && !agents.empty?
        raise Error, "profile #{profile} must be a non-empty object"
      end

      agents.each do |agent, value|
        if agent == 'providers'
          unless value.is_a?(Array) && value.size == STAGE_COUNT && value.all? { |v| v == 'AUTO' || AGENTS.include?(v) }
            raise Error, "profile #{profile} requires four valid stage providers"
          end
          settings[profile][agent] = value.dup
          next
        end
        raise Error, "profile #{profile} contains an unknown agent key" unless AGENTS.include?(agent)

        settings[profile][agent] = stages_for(value, "#{profile}.#{agent}")
      end
    end
    settings
  end

  def self.stages_for(value, where)
    if value.is_a?(Array) && value.length == 2 && !value.first.is_a?(Array)
      model, effort = validate_pair(value, where)
      Array.new(STAGE_COUNT) { [model.dup, effort.dup] }
    elsif value.is_a?(Array) && value.length == STAGE_COUNT && value.all? { |item| item.is_a?(Array) }
      value.map { |pair| validate_pair(pair, where) }
    else
      raise Error, "#{where} must be [model, effort] or #{STAGE_COUNT} such pairs"
    end
  end

  def self.validate_pair(pair, where)
    unless pair.is_a?(Array) && pair.length == 2 && pair.all? { |item| item.is_a?(String) }
      raise Error, "#{where} entries must be [model, effort] strings"
    end

    model, effort = pair
    raise Error, "#{where} has an invalid model name" unless MODEL_PATTERN.match?(model)
    raise Error, "#{where} has an unknown effort" unless EFFORTS.include?(effort)

    [model.dup, effort.dup]
  end

  private_class_method :read_limited, :parse, :apply_overrides, :stages_for, :validate_pair
end
