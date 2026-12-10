# Only model identifiers and supported effort levels cross the dashboard connection.
module ModelCatalog
  module_function

  def codex(input, output)
    input.sync = true
    input.puts JSON.generate(method: 'initialize', id: 1, params: {clientInfo: {name: 'lidrelay', version: '1'}})
    while (line = output.gets(1024 * 1024))
      message = JSON.parse(line)
      break if message['error']
      case message['id']
      when 1
        input.puts JSON.generate(method: 'initialized', params: {})
        input.puts JSON.generate(method: 'model/list', id: 2, params: {limit: 100})
      when 2
        return Array(message.dig('result', 'data')).first(100).each_with_object({}) do |entry, rows|
          next unless entry.is_a?(Hash) && !entry['hidden']
          id = entry['model'] || entry['id']
          next unless id.is_a?(String) && ModelSettings::MODEL_PATTERN.match?(id)
          levels = Array(entry['supportedReasoningEfforts']).map { |e| e['reasoningEffort'] if e.is_a?(Hash) }
          rows[id] = levels & ModelSettings::EFFORTS
        end
      end
    end
    {}
  end

  def antigravity(text)
    text.each_line.each_with_object({}) do |line, rows|
      id, title = line.strip.split(/\t+/, 2)
      next unless title && ModelSettings::MODEL_PATTERN.match?(id)
      level = id.split('-').last
      rows[id] = ModelSettings::EFFORTS.include?(level) ? [level] : []
      break rows if rows.size >= 100
    end
  end

  def read
    # Both commands are metadata-only. Do not hold models.json.lock while waiting.
    queries = {
      'CODEX' => Thread.new { quota_process('CODEX', 'app-server') { |i,o| codex(i,o) } },
      'ANTIGRAVITY' => Thread.new do
        quota_process('ANTIGRAVITY', 'models') do |i,o|
          i.close
          antigravity(o.read(256 * 1024).to_s)
        end
      end
    }
    queries.transform_values { |thread| thread.value.is_a?(Hash) ? thread.value : {} }
  end
end
