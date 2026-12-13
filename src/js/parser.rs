use crate::js::ast::{BinaryOp, Expr, Program, Stmt, UnaryOp, VarKind};
use crate::js::lexer::{JsLexer, JsToken};

type ParsedParams = (Vec<String>, Option<String>, Vec<Stmt>);

/// Parseur ECMAScript récursif descendant -> `Program`.
pub struct JsParser {
    tokens: Vec<JsToken>,
    pos: usize,
    depth: usize,
}

impl JsParser {
    pub fn parse(source: &str) -> Result<Program, String> {
        let tokens = JsLexer::tokenize(source)?;
        let mut parser = Self {
            tokens,
            pos: 0,
            depth: 0,
        };
        let mut body = Vec::new();
        while !parser.at_eof() {
            body.push(parser.parse_stmt()?);
        }
        Ok(Program { body })
    }

    #[inline]
    fn peek(&self) -> &JsToken {
        self.tokens.get(self.pos).unwrap_or(&JsToken::Eof)
    }

    #[inline]
    fn peek_at(&self, offset: usize) -> &JsToken {
        self.tokens.get(self.pos + offset).unwrap_or(&JsToken::Eof)
    }

    #[inline]
    fn at_eof(&self) -> bool {
        matches!(self.peek(), JsToken::Eof)
    }

    #[inline]
    fn advance(&mut self) -> JsToken {
        let t = self.peek().clone();
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        t
    }

    fn expect(&mut self, expected: &JsToken) -> Result<(), String> {
        if self.peek() == expected {
            self.advance();
            Ok(())
        } else {
            Err(format!("attendu {expected:?}, trouvé {:?}", self.peek()))
        }
    }

    fn consume_semicolon_optional(&mut self) {
        if matches!(self.peek(), JsToken::Semicolon) {
            self.advance();
        }
    }

    fn expect_ident(&mut self) -> Result<String, String> {
        match self.advance() {
            JsToken::Ident(s) => Ok(s),
            other => Err(format!("identifiant attendu, trouvé {other:?}")),
        }
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        if self.depth >= 96 {
            return Err("profondeur syntaxique maximale dépassée".to_string());
        }
        self.depth += 1;
        let res = match self.peek() {
            JsToken::Semicolon => {
                self.advance();
                Ok(Stmt::Empty)
            }
            JsToken::LBrace => Ok(Stmt::Block(self.parse_block()?)),
            JsToken::Let => self.parse_var_decl(VarKind::Let),
            JsToken::Const => self.parse_var_decl(VarKind::Const),
            JsToken::Var => self.parse_var_decl(VarKind::Var),
            JsToken::Function => self.parse_function_decl(),
            JsToken::If => self.parse_if(),
            JsToken::While => self.parse_while(),
            JsToken::For => self.parse_for(),
            JsToken::Return => {
                self.advance();
                let val = if matches!(
                    self.peek(),
                    JsToken::Semicolon | JsToken::RBrace | JsToken::Eof
                ) {
                    None
                } else {
                    Some(self.parse_expr()?)
                };
                self.consume_semicolon_optional();
                Ok(Stmt::Return(val))
            }
            JsToken::Break => {
                self.advance();
                self.consume_semicolon_optional();
                Ok(Stmt::Break)
            }
            JsToken::Continue => {
                self.advance();
                self.consume_semicolon_optional();
                Ok(Stmt::Continue)
            }
            JsToken::Throw => {
                self.advance();
                let expr = self.parse_expr()?;
                self.consume_semicolon_optional();
                Ok(Stmt::Throw(expr))
            }
            JsToken::Try => self.parse_try_catch(),
            _ => {
                let expr = self.parse_expr()?;
                self.consume_semicolon_optional();
                Ok(Stmt::Expr(expr))
            }
        };
        self.depth -= 1;
        res
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect(&JsToken::LBrace)?;
        let mut stmts = Vec::new();
        while !matches!(self.peek(), JsToken::RBrace | JsToken::Eof) {
            stmts.push(self.parse_stmt()?);
        }
        self.expect(&JsToken::RBrace)?;
        Ok(stmts)
    }

    fn parse_var_decl(&mut self, kind: VarKind) -> Result<Stmt, String> {
        self.advance();
        let mut stmts = Vec::new();
        loop {
            match self.peek() {
                JsToken::LBracket => {
                    self.advance();
                    let mut names: Vec<Option<(String, Option<Expr>, bool)>> = Vec::new();
                    while !matches!(self.peek(), JsToken::RBracket | JsToken::Eof) {
                        if matches!(self.peek(), JsToken::Comma) {
                            names.push(None);
                            self.advance();
                            continue;
                        }
                        if matches!(self.peek(), JsToken::DotDotDot) {
                            self.advance();
                            let n = self.expect_ident()?;
                            names.push(Some((n, None, true)));
                            break;
                        }
                        let n = self.expect_ident()?;
                        let def = if matches!(self.peek(), JsToken::Eq) {
                            self.advance();
                            Some(self.parse_assignment()?)
                        } else {
                            None
                        };
                        names.push(Some((n, def, false)));
                        if matches!(self.peek(), JsToken::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(&JsToken::RBracket)?;
                    self.expect(&JsToken::Eq)?;
                    let init_expr = self.parse_assignment()?;
                    let tmp = format!("__destr_{}", self.pos);
                    stmts.push(Stmt::VarDecl {
                        kind,
                        name: tmp.clone(),
                        init: Some(init_expr),
                    });
                    for (idx, opt_entry) in names.into_iter().enumerate() {
                        if let Some((n, def, is_rest)) = opt_entry {
                            let val_expr = if is_rest {
                                Expr::Call {
                                    callee: Box::new(Expr::Member {
                                        object: Box::new(Expr::Ident(tmp.clone())),
                                        property: Box::new(Expr::String("slice".to_string())),
                                        computed: false,
                                    }),
                                    args: vec![Expr::Number(idx as f64)],
                                }
                            } else {
                                let elem = Expr::Member {
                                    object: Box::new(Expr::Ident(tmp.clone())),
                                    property: Box::new(Expr::Number(idx as f64)),
                                    computed: true,
                                };
                                if let Some(d) = def {
                                    Expr::Ternary {
                                        cond: Box::new(Expr::Binary {
                                            op: BinaryOp::StrictEq,
                                            left: Box::new(elem.clone()),
                                            right: Box::new(Expr::Undefined),
                                        }),
                                        then_branch: Box::new(d),
                                        else_branch: Box::new(elem),
                                    }
                                } else {
                                    elem
                                }
                            };
                            stmts.push(Stmt::VarDecl {
                                kind,
                                name: n,
                                init: Some(val_expr),
                            });
                        }
                    }
                }
                JsToken::LBrace => {
                    self.advance();
                    let mut names = Vec::new();
                    while !matches!(self.peek(), JsToken::RBrace | JsToken::Eof) {
                        let key = self.expect_ident()?;
                        let binding = if matches!(self.peek(), JsToken::Colon) {
                            self.advance();
                            self.expect_ident()?
                        } else {
                            key.clone()
                        };
                        let def = if matches!(self.peek(), JsToken::Eq) {
                            self.advance();
                            Some(self.parse_assignment()?)
                        } else {
                            None
                        };
                        names.push((key, binding, def));
                        if matches!(self.peek(), JsToken::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(&JsToken::RBrace)?;
                    self.expect(&JsToken::Eq)?;
                    let init_expr = self.parse_assignment()?;
                    let tmp = format!("__destr_{}", self.pos);
                    stmts.push(Stmt::VarDecl {
                        kind,
                        name: tmp.clone(),
                        init: Some(init_expr),
                    });
                    for (key, binding, def) in names {
                        let prop = Expr::Member {
                            object: Box::new(Expr::Ident(tmp.clone())),
                            property: Box::new(Expr::String(key)),
                            computed: false,
                        };
                        let val_expr = if let Some(d) = def {
                            Expr::Ternary {
                                cond: Box::new(Expr::Binary {
                                    op: BinaryOp::StrictEq,
                                    left: Box::new(prop.clone()),
                                    right: Box::new(Expr::Undefined),
                                }),
                                then_branch: Box::new(d),
                                else_branch: Box::new(prop),
                            }
                        } else {
                            prop
                        };
                        stmts.push(Stmt::VarDecl {
                            kind,
                            name: binding,
                            init: Some(val_expr),
                        });
                    }
                }
                _ => {
                    let name = self.expect_ident()?;
                    let init = if matches!(self.peek(), JsToken::Eq) {
                        self.advance();
                        Some(self.parse_assignment()?)
                    } else {
                        None
                    };
                    stmts.push(Stmt::VarDecl { kind, name, init });
                }
            }

            if matches!(self.peek(), JsToken::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.consume_semicolon_optional();
        if stmts.len() == 1 {
            Ok(stmts.pop().unwrap())
        } else {
            Ok(Stmt::Block(stmts))
        }
    }

    fn parse_function_decl(&mut self) -> Result<Stmt, String> {
        self.expect(&JsToken::Function)?;
        if matches!(self.peek(), JsToken::Star) {
            self.advance();
        }
        let name = self.expect_ident()?;
        let (params, rest_param, mut prelude) = self.parse_params()?;
        let mut body = self.parse_block()?;
        if !prelude.is_empty() {
            prelude.append(&mut body);
            body = prelude;
        }
        Ok(Stmt::FunctionDecl {
            name,
            params,
            rest_param,
            body,
        })
    }

    fn parse_params(&mut self) -> Result<ParsedParams, String> {
        self.expect(&JsToken::LParen)?;
        let mut params = Vec::new();
        let mut rest_param = None;
        let mut prelude = Vec::new();
        while !matches!(self.peek(), JsToken::RParen | JsToken::Eof) {
            if matches!(self.peek(), JsToken::DotDotDot) {
                self.advance();
                rest_param = Some(self.expect_ident()?);
                break;
            }
            let p_name = match self.peek() {
                JsToken::LBracket => {
                    self.advance();
                    let mut items = Vec::new();
                    while !matches!(self.peek(), JsToken::RBracket | JsToken::Eof) {
                        if matches!(self.peek(), JsToken::Comma) {
                            items.push(None);
                            self.advance();
                            continue;
                        }
                        items.push(Some(self.expect_ident()?));
                        if matches!(self.peek(), JsToken::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(&JsToken::RBracket)?;
                    let tmp = format!("__param_{}", params.len());
                    for (idx, opt_n) in items.into_iter().enumerate() {
                        if let Some(n) = opt_n {
                            prelude.push(Stmt::VarDecl {
                                kind: VarKind::Let,
                                name: n,
                                init: Some(Expr::Member {
                                    object: Box::new(Expr::Ident(tmp.clone())),
                                    property: Box::new(Expr::Number(idx as f64)),
                                    computed: true,
                                }),
                            });
                        }
                    }
                    tmp
                }
                JsToken::LBrace => {
                    self.advance();
                    let mut keys = Vec::new();
                    while !matches!(self.peek(), JsToken::RBrace | JsToken::Eof) {
                        let key = self.expect_ident()?;
                        let binding = if matches!(self.peek(), JsToken::Colon) {
                            self.advance();
                            self.expect_ident()?
                        } else {
                            key.clone()
                        };
                        keys.push((key, binding));
                        if matches!(self.peek(), JsToken::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(&JsToken::RBrace)?;
                    let tmp = format!("__param_{}", params.len());
                    for (key, binding) in keys {
                        prelude.push(Stmt::VarDecl {
                            kind: VarKind::Let,
                            name: binding,
                            init: Some(Expr::Member {
                                object: Box::new(Expr::Ident(tmp.clone())),
                                property: Box::new(Expr::String(key)),
                                computed: false,
                            }),
                        });
                    }
                    tmp
                }
                _ => self.expect_ident()?,
            };
            if matches!(self.peek(), JsToken::Eq) {
                self.advance();
                let default_expr = self.parse_assignment()?;
                prelude.push(Stmt::If {
                    cond: Expr::Binary {
                        op: BinaryOp::StrictEq,
                        left: Box::new(Expr::Ident(p_name.clone())),
                        right: Box::new(Expr::Undefined),
                    },
                    then_branch: Box::new(Stmt::Expr(Expr::Assign {
                        name: p_name.clone(),
                        value: Box::new(default_expr),
                    })),
                    else_branch: None,
                });
            }
            params.push(p_name);
            if matches!(self.peek(), JsToken::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(&JsToken::RParen)?;
        Ok((params, rest_param, prelude))
    }

    fn parse_if(&mut self) -> Result<Stmt, String> {
        self.expect(&JsToken::If)?;
        self.expect(&JsToken::LParen)?;
        let cond = self.parse_expr()?;
        self.expect(&JsToken::RParen)?;
        let then_branch = Box::new(self.parse_stmt()?);
        let else_branch = if matches!(self.peek(), JsToken::Else) {
            self.advance();
            Some(Box::new(self.parse_stmt()?))
        } else {
            None
        };
        Ok(Stmt::If {
            cond,
            then_branch,
            else_branch,
        })
    }

    fn parse_while(&mut self) -> Result<Stmt, String> {
        self.expect(&JsToken::While)?;
        self.expect(&JsToken::LParen)?;
        let cond = self.parse_expr()?;
        self.expect(&JsToken::RParen)?;
        let body = Box::new(self.parse_stmt()?);
        Ok(Stmt::While { cond, body })
    }

    fn parse_for(&mut self) -> Result<Stmt, String> {
        self.expect(&JsToken::For)?;
        self.expect(&JsToken::LParen)?;

        // Détecter `for (let x of arr)` ou `for (x of arr)`
        if matches!(self.peek(), JsToken::Let | JsToken::Const | JsToken::Var)
            && matches!(self.peek_at(2), JsToken::Of)
        {
            let kind = match self.advance() {
                JsToken::Let => VarKind::Let,
                JsToken::Const => VarKind::Const,
                _ => VarKind::Var,
            };
            let binding = self.expect_ident()?;
            self.expect(&JsToken::Of)?;
            let iterable = self.parse_expr()?;
            self.expect(&JsToken::RParen)?;
            let body = Box::new(self.parse_stmt()?);
            return Ok(Stmt::ForOf {
                kind,
                binding,
                iterable,
                body,
            });
        }
        if matches!(self.peek(), JsToken::Ident(_)) && matches!(self.peek_at(1), JsToken::Of) {
            let binding = self.expect_ident()?;
            self.expect(&JsToken::Of)?;
            let iterable = self.parse_expr()?;
            self.expect(&JsToken::RParen)?;
            let body = Box::new(self.parse_stmt()?);
            return Ok(Stmt::ForOf {
                kind: VarKind::Var,
                binding,
                iterable,
                body,
            });
        }

        let init = match self.peek() {
            JsToken::Semicolon => {
                self.advance();
                None
            }
            JsToken::Let => Some(Box::new(self.parse_var_decl(VarKind::Let)?)),
            JsToken::Const => Some(Box::new(self.parse_var_decl(VarKind::Const)?)),
            JsToken::Var => Some(Box::new(self.parse_var_decl(VarKind::Var)?)),
            _ => {
                let e = self.parse_expr()?;
                self.expect(&JsToken::Semicolon)?;
                Some(Box::new(Stmt::Expr(e)))
            }
        };

        let cond = if matches!(self.peek(), JsToken::Semicolon) {
            None
        } else {
            Some(self.parse_expr()?)
        };
        self.expect(&JsToken::Semicolon)?;

        let update = if matches!(self.peek(), JsToken::RParen) {
            None
        } else {
            Some(self.parse_expr()?)
        };
        self.expect(&JsToken::RParen)?;

        let body = Box::new(self.parse_stmt()?);
        Ok(Stmt::For {
            init,
            cond,
            update,
            body,
        })
    }

    fn parse_try_catch(&mut self) -> Result<Stmt, String> {
        self.expect(&JsToken::Try)?;
        let try_block = self.parse_block()?;
        self.expect(&JsToken::Catch)?;
        let catch_param = if matches!(self.peek(), JsToken::LParen) {
            self.advance();
            let p = self.expect_ident()?;
            self.expect(&JsToken::RParen)?;
            Some(p)
        } else {
            None
        };
        let catch_block = self.parse_block()?;
        Ok(Stmt::TryCatch {
            try_block,
            catch_param,
            catch_block,
        })
    }

    pub fn parse_expr(&mut self) -> Result<Expr, String> {
        if self.depth >= 96 {
            return Err("profondeur d'expression maximale dépassée".to_string());
        }
        self.depth += 1;
        let res = self.parse_assignment();
        self.depth -= 1;
        res
    }

    fn parse_assignment(&mut self) -> Result<Expr, String> {
        // Fléchée 1 paramètre sans parenthèses : `x => ...`
        if let (JsToken::Ident(_), JsToken::Arrow) = (self.peek(), self.peek_at(1)) {
            let param = self.expect_ident()?;
            self.expect(&JsToken::Arrow)?;
            return self.parse_arrow_body(vec![param]);
        }

        // Fléchée avec parenthèses : `(a, b) => ...`
        if matches!(self.peek(), JsToken::LParen)
            && let Some(params) = self.try_arrow_params()
        {
            return self.parse_arrow_body(params);
        }

        let left = self.parse_ternary()?;
        match self.peek() {
            JsToken::Eq
            | JsToken::PlusEq
            | JsToken::MinusEq
            | JsToken::StarEq
            | JsToken::SlashEq => {
                let op = self.advance();
                let rhs = self.parse_assignment()?;
                let value = match op {
                    JsToken::Eq => rhs,
                    JsToken::PlusEq => Expr::Binary {
                        op: BinaryOp::Add,
                        left: Box::new(left.clone()),
                        right: Box::new(rhs),
                    },
                    JsToken::MinusEq => Expr::Binary {
                        op: BinaryOp::Sub,
                        left: Box::new(left.clone()),
                        right: Box::new(rhs),
                    },
                    JsToken::StarEq => Expr::Binary {
                        op: BinaryOp::Mul,
                        left: Box::new(left.clone()),
                        right: Box::new(rhs),
                    },
                    JsToken::SlashEq => Expr::Binary {
                        op: BinaryOp::Div,
                        left: Box::new(left.clone()),
                        right: Box::new(rhs),
                    },
                    _ => unreachable!(),
                };
                match left {
                    Expr::Ident(name) => Ok(Expr::Assign {
                        name,
                        value: Box::new(value),
                    }),
                    Expr::Member {
                        object, property, ..
                    } => Ok(Expr::AssignMember {
                        object,
                        property,
                        value: Box::new(value),
                    }),
                    _ => Err("cible d'assignation invalide".to_string()),
                }
            }
            _ => Ok(left),
        }
    }

    fn try_arrow_params(&mut self) -> Option<Vec<String>> {
        let save = self.pos;
        if !matches!(self.advance(), JsToken::LParen) {
            self.pos = save;
            return None;
        }
        let mut params = Vec::new();
        while !matches!(self.peek(), JsToken::RParen) {
            if let JsToken::Ident(name) = self.advance() {
                params.push(name);
            } else {
                self.pos = save;
                return None;
            }
            if matches!(self.peek(), JsToken::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        if !matches!(self.advance(), JsToken::RParen) || !matches!(self.advance(), JsToken::Arrow) {
            self.pos = save;
            return None;
        }
        Some(params)
    }

    fn parse_arrow_body(&mut self, params: Vec<String>) -> Result<Expr, String> {
        let body = if matches!(self.peek(), JsToken::LBrace) {
            self.parse_block()?
        } else {
            let expr = self.parse_assignment()?;
            vec![Stmt::Return(Some(expr))]
        };
        Ok(Expr::Function {
            name: None,
            params,
            rest_param: None,
            body,
        })
    }

    fn parse_ternary(&mut self) -> Result<Expr, String> {
        let cond = self.parse_nullish_or()?;
        if matches!(self.peek(), JsToken::Question) {
            self.advance();
            let then_branch = self.parse_assignment()?;
            self.expect(&JsToken::Colon)?;
            let else_branch = self.parse_assignment()?;
            Ok(Expr::Ternary {
                cond: Box::new(cond),
                then_branch: Box::new(then_branch),
                else_branch: Box::new(else_branch),
            })
        } else {
            Ok(cond)
        }
    }

    fn parse_nullish_or(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_and()?;
        while matches!(self.peek(), JsToken::OrOr | JsToken::Nullish) {
            let op = match self.advance() {
                JsToken::OrOr => BinaryOp::Or,
                _ => BinaryOp::Nullish,
            };
            let right = self.parse_and()?;
            expr = Expr::Binary {
                op,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }
        Ok(expr)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_equality()?;
        while matches!(self.peek(), JsToken::AndAnd) {
            self.advance();
            let right = self.parse_equality()?;
            expr = Expr::Binary {
                op: BinaryOp::And,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }
        Ok(expr)
    }

    fn parse_equality(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_comparison()?;
        while matches!(
            self.peek(),
            JsToken::EqEq | JsToken::BangEq | JsToken::EqEqEq | JsToken::BangEqEq
        ) {
            let op = match self.advance() {
                JsToken::EqEq => BinaryOp::Eq,
                JsToken::BangEq => BinaryOp::Neq,
                JsToken::EqEqEq => BinaryOp::StrictEq,
                _ => BinaryOp::StrictNeq,
            };
            let right = self.parse_comparison()?;
            expr = Expr::Binary {
                op,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }
        Ok(expr)
    }

    fn parse_comparison(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_term()?;
        while matches!(
            self.peek(),
            JsToken::Lt
                | JsToken::LtEq
                | JsToken::Gt
                | JsToken::GtEq
                | JsToken::In
                | JsToken::Instanceof
        ) {
            let op = match self.advance() {
                JsToken::Lt => BinaryOp::Lt,
                JsToken::LtEq => BinaryOp::Le,
                JsToken::Gt => BinaryOp::Gt,
                JsToken::GtEq => BinaryOp::Ge,
                JsToken::In => BinaryOp::In,
                _ => BinaryOp::Instanceof,
            };
            let right = self.parse_term()?;
            expr = Expr::Binary {
                op,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }
        Ok(expr)
    }

    fn parse_term(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_factor()?;
        while matches!(self.peek(), JsToken::Plus | JsToken::Minus) {
            let op = match self.advance() {
                JsToken::Plus => BinaryOp::Add,
                _ => BinaryOp::Sub,
            };
            let right = self.parse_factor()?;
            expr = Expr::Binary {
                op,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }
        Ok(expr)
    }

    fn parse_factor(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_unary()?;
        while matches!(
            self.peek(),
            JsToken::Star | JsToken::Slash | JsToken::Percent
        ) {
            let op = match self.advance() {
                JsToken::Star => BinaryOp::Mul,
                JsToken::Slash => BinaryOp::Div,
                _ => BinaryOp::Mod,
            };
            let right = self.parse_unary()?;
            expr = Expr::Binary {
                op,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }
        Ok(expr)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if self.depth >= 96 {
            return Err("profondeur unaire maximale dépassée".to_string());
        }
        self.depth += 1;
        let res = match self.peek() {
            JsToken::Plus => {
                self.advance();
                Ok(Expr::Unary {
                    op: UnaryOp::Plus,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            JsToken::Minus => {
                self.advance();
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            JsToken::Bang => {
                self.advance();
                Ok(Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            JsToken::Typeof => {
                self.advance();
                Ok(Expr::Unary {
                    op: UnaryOp::Typeof,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            JsToken::PlusPlus | JsToken::MinusMinus => {
                let inc = matches!(self.advance(), JsToken::PlusPlus);
                let name = self.expect_ident()?;
                Ok(Expr::Update {
                    name,
                    increment: inc,
                    prefix: true,
                })
            }
            JsToken::New => {
                self.advance();
                self.parse_postfix()
            }
            _ => self.parse_postfix(),
        };
        self.depth -= 1;
        res
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek() {
                JsToken::Dot => {
                    self.advance();
                    let prop = self.expect_ident()?;
                    expr = Expr::Member {
                        object: Box::new(expr),
                        property: Box::new(Expr::String(prop)),
                        computed: false,
                    };
                }
                JsToken::LBracket => {
                    self.advance();
                    let idx = self.parse_expr()?;
                    self.expect(&JsToken::RBracket)?;
                    expr = Expr::Member {
                        object: Box::new(expr),
                        property: Box::new(idx),
                        computed: true,
                    };
                }
                JsToken::LParen => {
                    self.advance();
                    let mut args = Vec::new();
                    while !matches!(self.peek(), JsToken::RParen | JsToken::Eof) {
                        if matches!(self.peek(), JsToken::DotDotDot) {
                            self.advance();
                            args.push(Expr::Spread(Box::new(self.parse_assignment()?)));
                        } else {
                            args.push(self.parse_assignment()?);
                        }
                        if matches!(self.peek(), JsToken::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(&JsToken::RParen)?;
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                    };
                }
                JsToken::PlusPlus | JsToken::MinusMinus => {
                    let inc = matches!(self.advance(), JsToken::PlusPlus);
                    if let Expr::Ident(name) = expr {
                        expr = Expr::Update {
                            name,
                            increment: inc,
                            prefix: false,
                        };
                    } else {
                        return Err("opérateur postfixe invalide".to_string());
                    }
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.advance() {
            JsToken::Number(n) => Ok(Expr::Number(n)),
            JsToken::String(s) => Ok(Expr::String(s)),
            JsToken::True => Ok(Expr::Bool(true)),
            JsToken::False => Ok(Expr::Bool(false)),
            JsToken::Null => Ok(Expr::Null),
            JsToken::Undefined => Ok(Expr::Undefined),
            JsToken::Ident(name) => Ok(Expr::Ident(name)),
            JsToken::LParen => {
                let expr = self.parse_expr()?;
                self.expect(&JsToken::RParen)?;
                Ok(expr)
            }
            JsToken::LBracket => {
                let mut items = Vec::new();
                while !matches!(self.peek(), JsToken::RBracket | JsToken::Eof) {
                    if matches!(self.peek(), JsToken::Comma) {
                        items.push(Expr::Undefined);
                        self.advance();
                        continue;
                    }
                    if matches!(self.peek(), JsToken::DotDotDot) {
                        self.advance();
                        items.push(Expr::Spread(Box::new(self.parse_assignment()?)));
                    } else {
                        items.push(self.parse_assignment()?);
                    }
                    if matches!(self.peek(), JsToken::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(&JsToken::RBracket)?;
                Ok(Expr::Array(items))
            }
            JsToken::LBrace => {
                let mut entries = Vec::new();
                while !matches!(self.peek(), JsToken::RBrace | JsToken::Eof) {
                    if matches!(self.peek(), JsToken::Star) {
                        self.advance();
                    }
                    let (key_expr, shorthand_ident) = if matches!(self.peek(), JsToken::LBracket) {
                        self.advance();
                        let k = self.parse_assignment()?;
                        self.expect(&JsToken::RBracket)?;
                        (k, None)
                    } else {
                        let key = match self.advance() {
                            JsToken::Ident(k) | JsToken::String(k) => k,
                            JsToken::Number(n) => {
                                if n.fract() == 0.0 {
                                    format!("{}", n as i64)
                                } else {
                                    n.to_string()
                                }
                            }
                            JsToken::True => "true".to_string(),
                            JsToken::False => "false".to_string(),
                            JsToken::Null => "null".to_string(),
                            JsToken::Undefined => "undefined".to_string(),
                            JsToken::Return => "return".to_string(),
                            JsToken::If => "if".to_string(),
                            JsToken::Else => "else".to_string(),
                            JsToken::For => "for".to_string(),
                            JsToken::While => "while".to_string(),
                            JsToken::Let => "let".to_string(),
                            JsToken::Const => "const".to_string(),
                            JsToken::Var => "var".to_string(),
                            JsToken::Function => "function".to_string(),
                            JsToken::Typeof => "typeof".to_string(),
                            JsToken::New => "new".to_string(),
                            JsToken::Try => "try".to_string(),
                            JsToken::Catch => "catch".to_string(),
                            JsToken::Throw => "throw".to_string(),
                            JsToken::Break => "break".to_string(),
                            JsToken::Continue => "continue".to_string(),
                            JsToken::Of => "of".to_string(),
                            JsToken::In => "in".to_string(),
                            JsToken::Instanceof => "instanceof".to_string(),
                            other => return Err(format!("clé d'objet attendue, trouvé {other:?}")),
                        };
                        (Expr::String(key.clone()), Some(key))
                    };
                    let val = if matches!(self.peek(), JsToken::Colon) {
                        self.advance();
                        self.parse_assignment()?
                    } else if matches!(self.peek(), JsToken::LParen) {
                        let (params, rest_param, mut prelude) = self.parse_params()?;
                        let mut body = self.parse_block()?;
                        if !prelude.is_empty() {
                            prelude.append(&mut body);
                            body = prelude;
                        }
                        Expr::Function {
                            name: shorthand_ident,
                            params,
                            rest_param,
                            body,
                        }
                    } else if let Some(ident) = shorthand_ident {
                        Expr::Ident(ident)
                    } else {
                        return Err("attendu ':' après clé calculée".to_string());
                    };
                    entries.push((key_expr, val));
                    if matches!(self.peek(), JsToken::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(&JsToken::RBrace)?;
                Ok(Expr::Object(entries))
            }
            JsToken::Function => {
                if matches!(self.peek(), JsToken::Star) {
                    self.advance();
                }
                let name = if matches!(self.peek(), JsToken::Ident(_)) {
                    Some(self.expect_ident()?)
                } else {
                    None
                };
                let (params, rest_param, mut prelude) = self.parse_params()?;
                let mut body = self.parse_block()?;
                if !prelude.is_empty() {
                    prelude.append(&mut body);
                    body = prelude;
                }
                Ok(Expr::Function {
                    name,
                    params,
                    rest_param,
                    body,
                })
            }
            other => Err(format!("expression inattendue: {other:?}")),
        }
    }
}
