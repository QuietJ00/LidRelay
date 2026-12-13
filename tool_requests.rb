module ToolRequests
  module_function
  GUIDE="\nFor development tasks only, optionally add tool_requests to your JSON, an array of up to 8 required Homebrew package names (e.g. openjdk, gradle, cmake). Only suggest tools needed on the execution Mac. When missing dependencies prevent progress, include only required official core formulae (no casks, taps or source builds) in tool_requests and set requires_install:true. In agent mode use tool blocked with those fields. The host pauses for explicit user approval and resumes this same task. Never install them yourself. Explain any blocking requirement in the summary."
  def clean(names)
    return [] unless names.is_a?(Array)
    names.first(8).select{|n|n.is_a?(String) && n.match?(/\A[a-z0-9][a-z0-9+_.@-]{0,119}\z/)}.uniq
  end

  def record(info,answer)
    names=clean(answer.delete('tool_requests'))
    info['requested_tools']=(clean(info['requested_tools'])|names).first(8) unless names.empty?
  end
end
