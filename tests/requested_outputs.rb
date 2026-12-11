require_relative '../deliverables'
{
  '이 png로 뭐가 보이는지 설명해줘'=>{},
  'csv 파일로 저장된 데이터 분석해줘'=>{},
  '10개 파일을 하나의 pdf로 합쳐줘'=>{'formats'=>['pdf'],'count'=>1},
  '완벽 요약정리 PDF/ 기출 풀이 PDF 이렇게 두개로 만들어줘'=>{'formats'=>['pdf'],'count'=>2},
  'CSV로 저장해줘'=>{'formats'=>['csv'],'count'=>1}
}.each do |request,expected|
  raise request unless Deliverables.requirements(request)==expected
end
begin
  Deliverables.requirements('PDF 21개로 만들어줘')
  raise 'accepted excessive output count'
rescue ArgumentError
end
