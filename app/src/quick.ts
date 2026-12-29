// Quick unlock is the OS keyring on desktops, the fingerprint on Android, Face ID or Touch ID on
// iPhones: the same switch, worded for each.
import { ios, mobile } from './api'
import { t } from './i18n'

export const quickTitle = () => (ios ? t('sync.quickIos') : mobile ? t('sync.quickPhone') : t('sync.quick'))

/** `available`: false when the OS store cannot be used (on Android: no fingerprint enrolled). */
export const quickHint = (available: boolean) =>
  !available
    ? mobile && !ios
      ? t('sync.quickNoFinger')
      : t('sync.quickNone')
    : ios
      ? t('sync.quickIosHint')
      : mobile
        ? t('sync.quickPhoneHint')
        : t('sync.quickHint')
