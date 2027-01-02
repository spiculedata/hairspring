import { configure } from '@testing-library/react';

// The library gives a page one second to show what a test waits for. A busy machine can need longer.
configure({ asyncUtilTimeout: 5_000 });
