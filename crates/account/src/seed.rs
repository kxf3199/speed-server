//! 可复现的种子数据：演示账号 + 可选 mock 用户（用于列表/虚拟滚动演示）。

use std::sync::Arc;

use chrono::{Duration, Utc};
use sqlx::PgPool;
use tokio::sync::Semaphore;

use crate::security;

pub struct SeedReport {
    pub special: usize,
    pub demo: usize,
}

struct Special {
    email: &'static str,
    name: &'static str,
    role: &'static str,
    status: &'static str,
    password: &'static str,
    created_days: i64,
    verified: bool,
}

const SPECIALS: &[Special] = &[
    Special {
        email: "admin@speedteam.dev",
        name: "陈立",
        role: "admin",
        status: "active",
        password: "Admin@2024",
        created_days: 214,
        verified: true,
    },
    Special {
        email: "ops@speedteam.dev",
        name: "周晓",
        role: "operator",
        status: "active",
        password: "Ops@2024",
        created_days: 186,
        verified: true,
    },
    Special {
        email: "demo@speedteam.dev",
        name: "林一",
        role: "user",
        status: "active",
        password: "Speed@2024",
        created_days: 96,
        verified: true,
    },
    Special {
        email: "pending@speedteam.dev",
        name: "许安",
        role: "user",
        status: "pending",
        password: "Speed@2024",
        created_days: 1,
        verified: false,
    },
    Special {
        email: "disabled@speedteam.dev",
        name: "赵敏",
        role: "user",
        status: "disabled",
        password: "Speed@2024",
        created_days: 140,
        verified: true,
    },
];

const SURNAME_CN: &[&str] = &[
    "张", "王", "李", "赵", "陈", "刘", "周", "吴", "徐", "孙", "马", "朱", "胡", "林", "郭", "何",
    "高", "罗", "郑", "梁", "谢", "宋", "唐", "许", "韩", "冯", "邓", "曹", "彭", "曾", "肖", "田",
    "董", "袁", "潘", "于", "蒋", "蔡", "余", "杜",
];
const SURNAME_PY: &[&str] = &[
    "zhang", "wang", "li", "zhao", "chen", "liu", "zhou", "wu", "xu", "sun", "ma", "zhu", "hu",
    "lin", "guo", "he", "gao", "luo", "zheng", "liang", "xie", "song", "tang", "xu", "han", "feng",
    "deng", "cao", "peng", "zeng", "xiao", "tian", "dong", "yuan", "pan", "yu", "jiang", "cai",
    "yu", "du",
];
const GIVEN_CN: &[&str] = &[
    "伟", "芳", "娜", "敏", "静", "磊", "洋", "艳", "勇", "军", "杰", "娟", "涛", "明", "超", "霞",
    "平", "刚", "桂英", "文", "辉", "丽", "鹏", "晨", "雪", "宁", "佳", "峰", "琳", "浩",
];
const GIVEN_PY: &[&str] = &[
    "wei", "fang", "na", "min", "jing", "lei", "yang", "yan", "yong", "jun", "jie", "juan", "tao",
    "ming", "chao", "xia", "ping", "gang", "guiying", "wen", "hui", "li", "peng", "chen", "xue",
    "ning", "jia", "feng", "lin", "hao",
];
const DOMAINS: &[&str] = &[
    "speedteam.dev",
    "example.com",
    "163.com",
    "qq.com",
    "gmail.com",
    "outlook.com",
];

pub async fn seed(
    pool: &PgPool,
    demo_users: usize,
) -> Result<SeedReport, Box<dyn std::error::Error>> {
    let sem = Arc::new(Semaphore::new(security::PASSWORD_CONCURRENCY));
    let now = Utc::now();
    let mut tx = pool.begin().await?;

    for special in SPECIALS {
        let hash = security::hash_password(&sem, special.password).await?;
        let created = now - Duration::days(special.created_days);
        let verified = special.verified.then_some(created);
        sqlx::query(
            r#"INSERT INTO users (email, password_hash, display_name, status, role,
                                  email_verified_at, created_at, password_updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$7)
               ON CONFLICT (lower(email)) DO UPDATE SET
                 password_hash = EXCLUDED.password_hash,
                 display_name = EXCLUDED.display_name,
                 status = EXCLUDED.status,
                 role = EXCLUDED.role,
                 email_verified_at = EXCLUDED.email_verified_at"#,
        )
        .bind(special.email)
        .bind(&hash)
        .bind(special.name)
        .bind(special.status)
        .bind(special.role)
        .bind(verified)
        .bind(created)
        .execute(&mut *tx)
        .await?;
    }

    let mut demo_count = 0usize;
    if demo_users > 0 {
        let hash = security::hash_password(&sem, "Speed@2024").await?;
        for i in 0..demo_users {
            let si = (i * 7 + 3) % SURNAME_CN.len();
            let gi = (i * 11 + 5) % GIVEN_CN.len();
            let email = format!(
                "{}.{}{}@{}",
                SURNAME_PY[si],
                GIVEN_PY[gi],
                i + 100,
                DOMAINS[i % DOMAINS.len()]
            );
            let name = format!("{}{}", SURNAME_CN[si], GIVEN_CN[gi]);
            let status = if i % 10 < 8 {
                "active"
            } else if i % 10 < 9 {
                "pending"
            } else {
                "disabled"
            };
            let role = if i % 97 == 0 {
                "admin"
            } else if i % 29 == 0 {
                "operator"
            } else {
                "user"
            };
            let created = now - Duration::days((3 + (i % 250)) as i64);
            let verified = (status != "pending").then_some(created);
            let result = sqlx::query(
                r#"INSERT INTO users (email, password_hash, display_name, status, role,
                                      email_verified_at, created_at, password_updated_at)
                   VALUES ($1,$2,$3,$4,$5,$6,$7,$7)
                   ON CONFLICT (lower(email)) DO NOTHING"#,
            )
            .bind(&email)
            .bind(&hash)
            .bind(&name)
            .bind(status)
            .bind(role)
            .bind(verified)
            .bind(created)
            .execute(&mut *tx)
            .await?;
            demo_count += result.rows_affected() as usize;
        }
    }

    tx.commit().await?;
    Ok(SeedReport {
        special: SPECIALS.len(),
        demo: demo_count,
    })
}
