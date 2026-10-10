import './TopBar.css'

export default function TopBar() {
  return (
    <header className="topbar">
      <div className="topbar__left">
        <strong className="topbar__brand">Command &amp; Control</strong>
        <span className="topbar__mission">Eastern Med</span>
      </div>
      <div className="topbar__right">
        <span className="badge">
          <span className="dot dot--active" /> Live
        </span>
        <button className="btn btn--primary">New Task</button>
      </div>
    </header>
  )
}
