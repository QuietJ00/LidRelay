# frozen_string_literal: true

# Structural gate for blind, read-only review answers and reviewer selection.
module ReviewGate
  ALLOWED_KEYS = %w[summary decisions remaining checks files edits review_ok].freeze

  module_function

  def valid?(answer)
    return false unless answer.is_a?(Hash)
    return false unless answer.keys.all? { |key| key.is_a?(String) || key.is_a?(Symbol) }

    data = answer.each_with_object({}) { |(key, value), acc| acc[key.to_s] = value }
    return false unless data.size == answer.size && (data.keys - ALLOWED_KEYS).empty?
    return false unless data['files'].is_a?(Hash) && data['files'].empty?
    return false if data.key?('edits') && !(data['edits'].is_a?(Array) && data['edits'].empty?)

    ok = data['review_ok']
    return true if true.equal?(ok)
    return false unless false.equal?(ok)

    remaining = data['remaining']
    remaining.is_a?(Array) && remaining.any? { |item| item.is_a?(String) && !item.strip.empty? }
  end

  def candidates(order, writers, quota)
    blocked = (Array(writers) + (quota || {}).keys).map(&:to_s)
    Array(order).reject { |name| blocked.include?(name.to_s) }
  end
end
