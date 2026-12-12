# frozen_string_literal: true

# GeneralRoute picks the deliverable formats a general natural-language
# request asks for. Pure Ruby 2.6: no model calls, no file or network access,
# no gems. The lidrelay dispatcher decides what to do with "code".
#
#   GeneralRoute.formats('PDF 논문을 분석해서 PPT 10장 만들어줘') # => ["pptx"]
#   GeneralRoute.formats('아무 요청', 'pdf,docx')                 # => ["pdf", "docx"]
module GeneralRoute
  ALLOWED = %w[pdf docx pptx xlsx md txt code].freeze

  # ASCII word edges that still let Korean particles touch a token ("pdf로").
  B = '(?<![a-z0-9])'
  E = '(?![a-z0-9])'

  # [format, pattern, strict]. Strict words are too common in ordinary prose
  # to count unless the sentence makes them an output.
  FORMAT_WORDS = [
    ['pdf', /#{B}pdf#{E}|피디에프/, false],
    ['docx', /#{B}docx#{E}|#{B}(?:ms|microsoft)\s*word#{E}|(?<![가-힣])워드(?!프레스)/, false],
    ['docx', /#{B}word#{E}/, true],
    ['pptx', /#{B}pptx?#{E}|#{B}power\s*point#{E}|파워\s*포인트|피피티/, false],
    ['xlsx', /#{B}xlsx?#{E}|#{B}excel#{E}|엑셀/, false],
    ['md', /#{B}(?:md|markdown)#{E}|마크다운/, false],
    ['txt', /#{B}txt#{E}|#{B}(?:plain\s+)?text\s+file#{E}|#{B}plain\s+text#{E}|메모장/, false],
    ['txt', /(?<![가-힣])텍스트(?:\s*파일)?/, true]
  ].freeze

  # Used only when no file format is named.
  GENRE_WORDS = [
    ['pptx', /발표\s*자료|슬라이드|프레젠테이션|프리젠테이션|#{B}(?:presentations?|slide\s*decks?|slides?|decks?)#{E}/],
    ['xlsx', /가계부|스프레드\s*시트|#{B}spreadsheets?#{E}/],
    ['docx', /보고서|리포트|레포트|문서|시나리오|기획서|계획서|제안서|#{B}(?:reports?|documents?|scenarios?|screenplays?)#{E}/]
  ].freeze

  # Development requests route to "code" before any format word is read, so
  # "PDF 변환 앱 만들어줘" is code, not pdf.
  CODE_PATTERNS = [
    /(?:앱|어플(?:리케이션)?|애플리케이션|프로그램|(?<!발표 )(?<!발표)스크립트|코드|함수|클래스|모듈|라이브러리|패키지|툴|챗봇|(?<![가-힣])봇|웹\s*사이트|웹\s*앱|홈페이지|서버|플러그인|매크로|크롤러|게임|#{B}(?:app|cli|api|sdk|gui)#{E})(?:\s*(?:을|를|이|가|도|좀|하나|한\s*개))*\s*(?:만들|개발(?!\s*(?:계획|일정|보고서|문서|기획서|제안서))|구현|짜|코딩|작성)/,
    /구현\s*해|코딩\s*해|리팩(?:터|토)링|디버깅|버그\s*(?:를\s*)?(?:수정|고쳐)/,
    /#{B}(?:build|implement|develop|code|program|write|create|make)\s+(?:(?!(?:about|on|for|of|from|with|in|and|or)#{E})[a-z0-9+#.-]+\s+){0,3}(?:apps?|applications?|scripts?|programs?|websites?|web\s*apps?|cli|api|bots?|plugins?|extensions?|library|tools?|crawlers?|scrapers?|servers?|games?)#{E}(?!\s+(?:(?:development|implementation)\s+)?(?:plans?|reports?|proposals?|documents?|documentation)#{E})/,
    /#{B}(?:implement|refactor|debug)#{E}|#{B}fix\s+(?:the\s+|a\s+|this\s+)?bugs?#{E}/
  ].freeze

  PAGE_COUNT = /\A\s*\d+\s*(?:장|페이지|쪽|매|슬라이드|pages?|slides?)/
  ANALYSIS_AFTER = /\A\s*(?:[가-힣a-z0-9]+\s+)?(?:을|를)?\s*(?:분석|요약|번역|검토|읽|해석|정리|참고|비교|추출|파싱|확인)/

  # Text right after a format word that makes it the requested output.
  OUTPUT_AFTER = [
    /\A\s*(?:파일|문서|형식|형태|포맷|버전|format|file)?\s*(?:으로|로)/,
    /\A\s*(?![가-힣a-z0-9]*(?:에서|의)(?:\s|\z))(?:[가-힣a-z0-9]*?[[가-힣a-z0-9]&&[^로]](?:을|를)?\s+)?(?:만들|작성|생성|제작|출력|저장|뽑아|내보내|써)/
  ].freeze

  OUTPUT_BEFORE = /(?:#{B}(?:to|as|into)(?:\s+(?:an?|the))?|#{B}in|#{B}(?:make|create|generate|write|produce|export|save|build|prepare|draft|output|give)(?:\s+(?:me|us|it|them|an?|the|one|\d+|short|simple|brief|new|clean))*)\s*\z/

  # Text right after a format word that makes it source material.
  INPUT_AFTER = [
    /\A\s*(?:파일|문서|논문|데이터|내용|표|시트|원본|첨부)?\s*(?:을|를|에서|의|에\s*있는|안의|속의)/,
    /\A\s*(?:논문|데이터|내용|원본|첨부|표|시트)\s*(?:으로|로)/,
    ANALYSIS_AFTER
  ].freeze

  INPUT_BEFORE = /#{B}(?:from|of|read|analy[sz]e|summari[sz]e|convert|translate|review|parse|open|extract|in\s+the)(?:\s+(?:an?|the|this|that|my|our|your|attached|these|those))*\s*\z/

  # Gap between two format words that joins them into one list ("PDF와 워드로").
  CONJUNCTION = /\A\s*(?:파일|문서|형식|(?:files?|documents?|reports?|decks?|slides?|spreadsheets?)#{E})?(?:\s*(?:와|과|이랑|랑|및|하고|그리고|또는|혹은|이나|나|,|\/|&|\+|#{B}(?:and|or)#{E})\s*)+(?:an?\s+|the\s+)?\z/

  # A genre word being analysed ("보고서를 요약해서") is not the deliverable.
  GENRE_INPUT_AFTER = [
    /\A\s*(?:을|를|에서|의|에\s*대해|내용을?)\s*(?:(?!만들|작성|생성|제작|써|그려)[^.?!\n]){0,15}?(?:분석|요약|번역|검토|읽|해석|설명|참고|비교|추출|확인|피드백|첨삭)/,
    /\A\s*(?:분석|요약|번역|검토|해석|첨삭)/
  ].freeze

  Mention = Struct.new(:format, :from, :to, :strict, :role)

  private_constant :B, :E, :FORMAT_WORDS, :GENRE_WORDS, :CODE_PATTERNS,
                   :PAGE_COUNT, :ANALYSIS_AFTER, :OUTPUT_AFTER, :OUTPUT_BEFORE,
                   :INPUT_AFTER, :INPUT_BEFORE, :CONJUNCTION, :GENRE_INPUT_AFTER, :Mention

  # Returns the requested deliverable formats, e.g. ["pdf", "docx"].
  # explicit is the --format value (comma list) and wins over inference.
  def self.formats(request, explicit = nil)
    return parse_explicit(explicit) unless explicit.nil?

    text = normalize(request)
    return ['code'] if CODE_PATTERNS.any? { |pattern| pattern.match?(text) }

    named = named_formats(text)
    return named unless named.empty?

    genres = genre_formats(text)
    genres.empty? ? ['md'] : genres
  end

  def self.parse_explicit(explicit)
    list = explicit.is_a?(Array) ? explicit.join(',') : explicit
    raise ArgumentError, '--format must be a comma-separated string' unless list.is_a?(String)

    items = list.split(',', -1).map { |item| item.strip.downcase }
    raise ArgumentError, '--format has an empty value' if items.empty? || items.any?(&:empty?)

    invalid = items - ALLOWED
    unless invalid.empty?
      raise ArgumentError, "unsupported --format: #{invalid.uniq.join(', ')} (allowed: #{ALLOWED.join(',')})"
    end

    raise ArgumentError,"Separate code and document requests" if items.include?("code") && items.uniq.size>1
    items.uniq
  end

  def self.normalize(request)
    text = request.to_s.dup.force_encoding(Encoding::UTF_8)
    text = text.scrub('') unless text.valid_encoding?
    text.unicode_normalize(:nfc).downcase
  end

  # An analysis request can list dozens of source formats. Only bind formats
  # with positive output evidence, even if another sentence says "write".
  def self.analysis?(text)
    text.match?(/검토|분석|대조|비교|확인|점검|요약|검증|읽어|읽고|피드백|평가|\b(?:review|inspect|read|check|compare|comparing|comparison|feedback|errors?|issues?|findings?|analyse|analyze|analysis|audit|summari[sz]e|summary|evaluate)\b/i)
  end

  def self.named_formats(text)
    mentions = find_mentions(text, FORMAT_WORDS)
    analysis=analysis?(text)
    mentions.each do |mention|
      mention.role = role_of(text, mention)
      next unless analysis
      before=text[0...mention.from]
      after=text[mention.to..-1]
      if before.match?(/\b(?:formulas?|errors?|issues?|data|find|found|changes?|values?|content|feedback|differences?)\s+(?:in|to)\s+(?:the\s+)?\z/)
        mention.role=:input
      elsif after.match?(/\A\s*(?:파일)?\s*(?:으로|로|을|를)?\s*(?:만들|생성|저장|작성|출력|제작)지\s*마/)
        mention.role=:input
      elsif after.match?(/\A\s*(?:이렇게\s*)?(?:두|한|세|\d+)\s*개로\s*(?:만들|제작|출력|저장|생성)/) ||
         before.match?(/(?:파일명|filename|결과물|output)\s*[:：]\s*[^\n,]*\z/) ||
         after.match?(/\A\s*(?:파일|문서)?\s*(?:정확히|총)?\s*\d+\s*개(?:로|를)?\s*(?:만들|생성|작성|제작|출력|내보내)/)
        mention.role=:output
      elsif before.end_with?('.') && !after.match?(/\A\s*(?:으로|로|을|를)?\s*(?:저장(?!된)|출력|작성|제작|생성|내보내|변환|만들)/)
        mention.role=before.match?(/\b(?:export|save|write|create|generate|make)\s+(?:(?:as|to)\s+)?[\w.-]+\.\z/) ? :output : :input
      elsif after.match?(/\A\s*(?:파일)?\s*(?:으로|로)\s*(?:검토|분석|확인|비교|대조|검증|제공된|저장된)/)
        mention.role=:input
      end
    end
    link_groups(text, mentions).each do |group|
      roles = group.map(&:role)
      shared = if roles.include?(:output) then :output
               elsif roles.include?(:input) then :input
               else :ambiguous
               end
      group.each { |mention| mention.role = shared }
    end

    picked = mentions.select { |mention| mention.role == :output }
    picked = mentions.select { |mention| mention.role == :ambiguous && !mention.strict } if picked.empty? && !analysis
    picked.map(&:format).uniq
  end

  def self.named_outputs(text)
    named_formats(normalize(text))
  end

  def self.genre_formats(text)
    find_mentions(text, GENRE_WORDS)
      .reject do |mention|
        GENRE_INPUT_AFTER.any? { |pattern| pattern.match?(text[mention.to..-1]) } ||
          INPUT_BEFORE.match?(text[0...mention.from])
      end
      .map(&:format)
      .uniq
  end

  # Non-overlapping matches in reading order; the longest match wins a tie.
  def self.find_mentions(text, table)
    found = []
    table.each do |format, pattern, strict|
      pos = 0
      while (match = pattern.match(text, pos))
        found << Mention.new(format, match.begin(0), match.end(0), strict ? true : false, nil)
        pos = [match.end(0), match.begin(0) + 1].max
      end
    end

    kept = []
    found.sort_by { |mention| [mention.from, mention.from - mention.to] }.each do |mention|
      kept << mention if kept.empty? || mention.from >= kept.last.to
    end
    kept
  end

  def self.role_of(text, mention)
    after = text[mention.to..-1]
    before = text[0...mention.from]
    return :output if OUTPUT_AFTER.any? { |pattern| pattern.match?(after) } || OUTPUT_BEFORE.match?(before)

    if (count = PAGE_COUNT.match(after))
      return :input if ANALYSIS_AFTER.match?(count.post_match) || INPUT_BEFORE.match?(before)

      return :output
    end

    return :input if INPUT_AFTER.any? { |pattern| pattern.match?(after) } || INPUT_BEFORE.match?(before)

    :ambiguous
  end

  def self.link_groups(text, mentions)
    groups = []
    mentions.each_with_index do |mention, index|
      previous = index.zero? ? nil : mentions[index - 1]
      if previous && CONJUNCTION.match?(text[previous.to...mention.from])
        groups.last << mention
      else
        groups << [mention]
      end
    end
    groups
  end

  private_class_method :parse_explicit, :normalize, :named_formats, :genre_formats,
                       :find_mentions, :role_of, :link_groups
end
