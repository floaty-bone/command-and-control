import logo from '../assets/image.svg'
import './TopBar.css'

/** `tasks` is the number of orders currently live across the fleet. */
export default function TopBar({ tasks }: { tasks: number }) {
  return (
    <header className="topbar">
      <div className="topbar__left">
        <span className="topbar__logo-wrap">
          <img className="topbar__logo" src={logo} alt="" />
        </span>
        <span className="topbar__mission">Eastern Med</span>
      </div>
      <div className="topbar__right">
        {tasks > 0 && (
          <span className="badge">
            {tasks} {tasks === 1 ? 'Task' : 'Tasks'}
          </span>
        )}
        <span className="badge">
          <span className="dot dot--active" /> Live
        </span>
      </div>
    </header>
  )
}
