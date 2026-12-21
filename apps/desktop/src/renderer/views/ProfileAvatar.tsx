import { Spinner } from '../components/Controls'
import { Icon } from '../components/Icon'
import { useAccount } from '../store/account'

/** The account's avatar (on the rail, where it opens Settings). */
export function ProfileAvatar() {
  const { user, isBusy, isReady } = useAccount()
  return (
    <span className="profile-avatar tw:relative tw:w-7 tw:h-7 tw:rounded-full tw:[background:var(--bubble-user)] tw:grid tw:[place-items:center] tw:flex-none tw:overflow-hidden" aria-hidden>
      {isBusy || !isReady ? <Spinner size={14} /> : user?.avatarURL ? (
        <img src={user.avatarURL} alt="" className="profile-avatar-image tw:w-full tw:h-full tw:object-cover" />
      ) : (
        <Icon name="person.fill" size={15} weight="medium" color="var(--secondary)" />
      )}
    </span>
  )
}
