//! 角色枚举 + 代码内权限矩阵（不建 RBAC 表，Q-10）。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Operator,
    Admin,
}

impl Role {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "user" => Some(Self::User),
            "operator" => Some(Self::Operator),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Operator => "operator",
            Self::Admin => "admin",
        }
    }

    pub fn is_staff(self) -> bool {
        matches!(self, Self::Operator | Self::Admin)
    }

    pub fn can(self, perm: Permission) -> bool {
        match self {
            Self::User => false,
            Self::Operator => matches!(
                perm,
                Permission::ViewUsers | Permission::ViewRoles | Permission::ViewAudit
            ),
            Self::Admin => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Permission {
    ViewUsers,
    ChangeStatus,
    ChangeRole,
    ResetPassword,
    RevokeSessions,
    ViewAudit,
    Export,
    ViewRoles,
}

pub const MATRIX: &[(Permission, &str, &str)] = &[
    (Permission::ViewUsers, "查看用户列表与详情", "view"),
    (Permission::ChangeStatus, "禁用 / 启用账号", "write"),
    (Permission::ChangeRole, "变更用户角色", "write"),
    (Permission::ResetPassword, "发送重置密码邮件", "write"),
    (Permission::RevokeSessions, "强制下线", "write"),
    (Permission::ViewAudit, "查看审计日志", "view"),
    (Permission::Export, "导出用户数据", "write"),
    (Permission::ViewRoles, "查看角色与权限", "view"),
];
