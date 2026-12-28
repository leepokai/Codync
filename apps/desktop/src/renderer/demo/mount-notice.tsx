import { createRoot } from 'react-dom/client'
import { DemoNoticeView } from './DemoNoticeView'

// The demo's notice gets a root of its own beside the app's, so the app's views stay as they ship.
const host = document.createElement('div')
document.body.append(host)
createRoot(host).render(<DemoNoticeView />)
