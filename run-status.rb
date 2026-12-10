# Shared run status classification for lidrelay and LidRelay.
# Pure Ruby 2.6, no external libraries, never mutates its input.

RUN_DISPLAY_LABELS = {
  'verified' => '검증 완료',
  'ai_reviewed' => 'AI 검토 완료',
  'review_incomplete' => '독립 검토 미완료',
  'needs_fix' => '수정 필요',
  'needs_user' => '사용자 확인 필요',
  'tests_failed' => '검증 실패'
}.freeze

RUN_DISPLAY_USER_STOP_REASON = '사용자 결정 또는 환경 확인 필요'.freeze

def run_visual_delivery_unconfirmed?(s, i)
  refs = i['references']
  visuals = refs.is_a?(Hash) ? Array(refs['visuals']) : []
  return false if visuals.empty?
  stages = i['stages'].is_a?(Array) ? i['stages'] : []
  delivered = stages.any? do |r|
    r.is_a?(Hash) && r['status'] == 'ok' && !Array(r['visual_input']).empty?
  end
  !delivered
end

# true/false when the last cycle records fixes, nil when no cycle data exists.
def run_last_cycle_fixes(i)
  cycles = i['cycles']
  return nil unless cycles.is_a?(Array)
  last = cycles.last
  return nil unless last.is_a?(Hash) && last.key?('fixes')
  fixes = last['fixes']
  return false if fixes.nil? || fixes == false
  return fixes.any? { |f| !f.to_s.strip.empty? } if fixes.is_a?(Array)
  return !fixes.empty? if fixes.is_a?(Hash)
  !fixes.to_s.strip.empty?
end

# Open fix request for runs without final_action. s['retry_tasks'] may already
# be resolved in an earlier cycle, so the last cycle's fixes take precedence.
def run_fix_requested?(s, i, approved)
  return false if approved == true
  last = run_last_cycle_fixes(i)
  return last unless last.nil?
  retry_tasks = s['retry_tasks']
  retry_tasks.is_a?(Array) && !retry_tasks.empty?
end

def run_display_status(s)
  i = s.is_a?(Hash) ? s['info'] : nil
  return nil unless i.is_a?(Hash)
  status = i['status']
  return status unless %w[review_required tests_failed verified].include?(status)

  verification = i['verification'].to_s.strip
  return 'tests_failed' if status == 'tests_failed' || verification.start_with?('failed:')

  final_action = i['final_action'].to_s.strip
  if verification.start_with?('blocked:') || %w[needs_user blocked].include?(final_action)
    return 'needs_user'
  end
  return 'needs_fix' if final_action == 'revise'

  approved = i.key?('approved') && !i['approved'].nil? ? i['approved'] : s['approved']

  # Older successful runs have no approved field at all; keep them verified.
  return 'verified' if status == 'verified' && approved.nil?

  if i['stop_reason'] == RUN_DISPLAY_USER_STOP_REASON || run_visual_delivery_unconfirmed?(s, i)
    return 'needs_user'
  end

  # New runs record final_action; it alone decides whether fixes are open.
  return 'needs_fix' if final_action.empty? && run_fix_requested?(s, i, approved)

  return 'needs_user' unless approved == true
  return 'review_incomplete' unless i['independent_review'] == true
  return 'verified' if verification.start_with?('passed')
  # Tests not being run is not by itself a reason for human review.
  return 'ai_reviewed' if verification.empty? || verification.start_with?('not run')

  'needs_user'
end
