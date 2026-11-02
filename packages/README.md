# TypeScript 바인딩

`hello_world`는 이미 배포된 Testnet 컨트랙트를 호출하는 바인딩입니다.
Astro 화면은 `apps/web`에 있으며 바인딩의 TypeScript 소스를 직접 사용합니다.
루트에서 `npm run setup`, `npm run dev`로 설치하고 실행합니다.

Rust 예제를 수정해도 기존 배포는 바뀌지 않습니다. 새 코드 사용 시 별도로
빌드·배포하고 바인딩을 다시 생성해야 합니다. Testnet 리셋 또는 계약 가용성에
따라 기존 주소의 호출이 실패할 수 있습니다.
