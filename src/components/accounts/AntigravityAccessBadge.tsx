import type { MouseEvent } from 'react';
import { AlertCircle, AlertTriangle, Ban, CheckCircle2, HelpCircle, ShieldCheck } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { AntigravityAccessInfo } from '../../types/account';
import { cn } from '../../utils/cn';

interface AntigravityAccessBadgeProps {
    access?: AntigravityAccessInfo;
    size?: 'sm' | 'md';
    onClick?: (e: MouseEvent) => void;
}

export function getAccessStatusMeta(
    access: AntigravityAccessInfo,
    t: (key: string, fallback: string) => string
): {
    label: string;
    tone: 'emerald' | 'teal' | 'amber' | 'orange' | 'rose' | 'gray';
} {
    switch (access.status) {
        case 'eligible':
            return {
                label: t('accounts.access.badge_eligible', '可登录反重力'),
                tone: 'emerald',
            };
        case 'needs_onboarding':
            return {
                label: t('accounts.access.badge_needs_onboarding', '有权限(待激活)'),
                tone: 'teal',
            };
        case 'validation_required':
            return {
                label: t('accounts.access.badge_validation_required', '需验证'),
                tone: 'amber',
            };
        case 'region_restricted':
            return {
                label: t('accounts.access.badge_region_restricted', '地区不支持'),
                tone: 'orange',
            };
        case 'age_restricted':
            return {
                label: t('accounts.access.badge_age_restricted', '年龄无资格'),
                tone: 'rose',
            };
        case 'workspace_restricted':
            return {
                label: t('accounts.access.badge_workspace_restricted', '企业域受限'),
                tone: 'orange',
            };
        case 'tos_banned':
            return {
                label: t('accounts.access.badge_tos_banned', 'TOS封禁'),
                tone: 'rose',
            };
        case 'token_invalid':
            return {
                label: t('accounts.access.badge_token_invalid', '凭证失效'),
                tone: 'rose',
            };
        case 'unknown':
            return {
                label: t('accounts.access.badge_unknown', '权限待重试'),
                tone: 'gray',
            };
        default:
            return {
                label: access.eligible
                    ? t('accounts.access.badge_eligible', '可登录反重力')
                    : t('accounts.access.badge_ineligible', '无反重力权限'),
                tone: access.eligible ? 'emerald' : 'rose',
            };
    }
}

export function AntigravityAccessBadge({ access, size = 'md', onClick }: AntigravityAccessBadgeProps) {
    const { t } = useTranslation();

    if (!access) {
        return null;
    }

    const meta = getAccessStatusMeta(access, (k, fb) => t(k, fb));
    const textSize = size === 'sm' ? 'text-[9px] px-1.5 py-0.5' : 'text-[10px] px-2 py-0.5';

    const toneClasses: Record<typeof meta.tone, string> = {
        emerald:
            'bg-emerald-50 text-emerald-700 border-emerald-200/80 dark:bg-emerald-950/40 dark:text-emerald-300 dark:border-emerald-800/50',
        teal:
            'bg-teal-50 text-teal-700 border-teal-200/80 dark:bg-teal-950/40 dark:text-teal-300 dark:border-teal-800/50',
        amber:
            'bg-amber-50 text-amber-700 border-amber-200/80 dark:bg-amber-950/40 dark:text-amber-300 dark:border-amber-800/50',
        orange:
            'bg-orange-50 text-orange-700 border-orange-200/80 dark:bg-orange-950/40 dark:text-orange-300 dark:border-orange-800/50',
        rose:
            'bg-rose-50 text-rose-700 border-rose-200/80 dark:bg-rose-950/40 dark:text-rose-300 dark:border-rose-800/50',
        gray:
            'bg-gray-100 text-gray-600 border-gray-200 dark:bg-white/5 dark:text-gray-400 dark:border-white/10',
    };

    const tooltipParts = [
        meta.label,
        access.tier_id ? `Tier: ${access.tier_id}` : '',
        access.project_id ? `Project: ${access.project_id}` : '',
        access.reason_code ? `Code: ${access.reason_code}` : '',
        access.reason_message || '',
        access.data_plane_verified ? '推理探针已核验' : '',
        access.checked_at ? `检测时间: ${new Date(access.checked_at * 1000).toLocaleString()}` : '',
    ].filter(Boolean);

    const renderIcon = () => {
        if (access.eligible) {
            return access.data_plane_verified ? (
                <ShieldCheck className="w-2.5 h-2.5 shrink-0" />
            ) : (
                <CheckCircle2 className="w-2.5 h-2.5 shrink-0" />
            );
        }
        if (access.status === 'tos_banned') {
            return <Ban className="w-2.5 h-2.5 shrink-0" />;
        }
        if (access.status === 'validation_required' || meta.tone === 'orange') {
            return <AlertTriangle className="w-2.5 h-2.5 shrink-0" />;
        }
        if (access.status === 'unknown') {
            return <HelpCircle className="w-2.5 h-2.5 shrink-0" />;
        }
        return <AlertCircle className="w-2.5 h-2.5 shrink-0" />;
    };

    return (
        <span
            onClick={onClick}
            title={tooltipParts.join(' · ')}
            className={cn(
                'inline-flex items-center gap-1 rounded-md font-bold shadow-2xs border transition-colors',
                textSize,
                toneClasses[meta.tone],
                onClick ? 'cursor-pointer' : 'cursor-default'
            )}
        >
            {renderIcon()}
            <span>{meta.label}</span>
        </span>
    );
}

export default AntigravityAccessBadge;
