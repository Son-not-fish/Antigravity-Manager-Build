import type { MouseEvent } from 'react';
import { CheckCircle2, AlertTriangle, AlertCircle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { SupplierAccountInfo } from '../../types/account';
import { cn } from '../../utils/cn';

interface SupplierStatusBadgeProps {
    info?: SupplierAccountInfo;
    size?: 'sm' | 'md';
    onClick?: (e: MouseEvent) => void;
}

function isRemoteHealthy(info: SupplierAccountInfo): boolean {
    if (info.disabled === true || info.schedulable === false) {
        return false;
    }
    if (!info.status) {
        return true;
    }
    const norm = info.status.trim().toLowerCase();
    return norm === 'active' || norm === 'ok' || norm === 'healthy' || norm === 'ready';
}

export function SupplierStatusBadge({ info, size = 'md', onClick }: SupplierStatusBadgeProps) {
    const { t } = useTranslation();

    if (!info) {
        return null;
    }

    const textSize = size === 'sm' ? 'text-[9px] px-1.5 py-0.5' : 'text-[10px] px-2 py-0.5';

    if (info.uploaded) {
        const healthy = isRemoteHealthy(info);
        const tooltipParts: string[] = [
            info.supplier_account_id ? `ID: ${info.supplier_account_id}` : '',
            info.tier_id ? `Tier: ${info.tier_id}` : '',
            info.status ? `Status: ${info.status}` : '',
            typeof info.requests_24h === 'number' ? `24h Req: ${info.requests_24h}` : '',
            typeof info.errors_24h === 'number' && info.errors_24h > 0 ? `24h Err: ${info.errors_24h}` : '',
            info.checked_at ? `Checked: ${new Date(info.checked_at * 1000).toLocaleString()}` : '',
        ].filter(Boolean);

        return (
            <span
                onClick={onClick}
                title={tooltipParts.join(' · ') || t('accounts.supplier.badge_uploaded', '已上台')}
                className={cn(
                    'inline-flex items-center gap-1 rounded-md font-bold shadow-2xs border transition-colors',
                    textSize,
                    onClick ? 'cursor-pointer' : 'cursor-default',
                    healthy
                        ? 'bg-cyan-50 text-cyan-700 border-cyan-200/70 dark:bg-cyan-950/40 dark:text-cyan-300 dark:border-cyan-800/50'
                        : 'bg-amber-50 text-amber-700 border-amber-200/70 dark:bg-amber-950/40 dark:text-amber-300 dark:border-amber-800/50'
                )}
            >
                {healthy ? (
                    <CheckCircle2 className="w-2.5 h-2.5 shrink-0" />
                ) : (
                    <AlertTriangle className="w-2.5 h-2.5 shrink-0" />
                )}
                <span>
                    {t('accounts.supplier.badge_uploaded', '已上台')}
                    {!healthy && info.status ? ` (${info.status})` : ''}
                </span>
            </span>
        );
    }

    const hasError = Boolean(info.last_error);
    const tooltip = info.last_error
        ? `${t('accounts.supplier.badge_unuploaded', '未上台')} · ${info.last_error}`
        : info.checked_at
            ? `${t('accounts.supplier.badge_unuploaded', '未上台')} · ${new Date(info.checked_at * 1000).toLocaleString()}`
            : t('accounts.supplier.badge_unuploaded', '未上台');

    return (
        <span
            onClick={onClick}
            title={tooltip}
            className={cn(
                'inline-flex items-center gap-1 rounded-md font-bold shadow-2xs border transition-colors',
                textSize,
                onClick ? 'cursor-pointer' : 'cursor-default',
                hasError
                    ? 'bg-rose-50 text-rose-600 border-rose-200/70 dark:bg-rose-950/40 dark:text-rose-300 dark:border-rose-800/50'
                    : 'bg-gray-100 text-gray-500 border-gray-200/80 dark:bg-white/5 dark:text-gray-400 dark:border-white/10'
            )}
        >
            {hasError && <AlertCircle className="w-2.5 h-2.5 shrink-0" />}
            <span>{t('accounts.supplier.badge_unuploaded', '未上台')}</span>
        </span>
    );
}

export default SupplierStatusBadge;
