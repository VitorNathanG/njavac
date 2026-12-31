use super::{compile, decode_full_class};
use crate::codegen::decode_instructions_with_pc;

/// Compile a class `L` that contains `before`, `code`, and `after`, with each
/// blank-separated token of `code` on its own line. List the opcodes of `method`
/// under the token whose line is in force: `3:? 1b ac` means that `iload_1` and
/// `ireturn` report the line of token 3, a `?`. `}` stands for the end of `code`.
fn token_lines(before: &str, code: &str, after: &str, method: &str) -> String {
    let source = format!(
        "public class L {{ static final boolean T = true; static int f; static boolean e; \
         static int g(int x) {{ return x; }} static boolean b() {{ return e; }} \
         static String q(String x) {{ return x; }} \
         static Integer[] h(int[] x) {{ return null; }} {before}\n{}\n{after} }}",
        code.split(' ').collect::<Vec<_>>().join("\n"),
    );
    let bytes = compile(&source, "L.java")
        .unwrap_or_else(|err| panic!("{code}: {:?}: {}", err.code, err.message));
    let class = decode_full_class(&bytes);
    let method = class
        .methods
        .iter()
        .find(|candidate| candidate.name == method)
        .expect("compiled method");
    let lines = method.lines.as_ref().expect("method line table");
    let mut listing = String::new();
    for (pc, _) in decode_instructions_with_pc(&method.code).expect("well-formed method code") {
        if let Some(&(_, line)) = lines.iter().find(|&&(start, _)| start == pc) {
            let index = usize::from(line) - 2;
            let token = code.split(' ').nth(index).unwrap_or("}");
            let separator = if listing.is_empty() { "" } else { " | " };
            listing += &format!("{separator}{index}:{token}");
        }
        listing += &format!(" {:02x}", method.code[usize::from(pc)]);
    }
    listing
}

fn assert_statement_lines(rows: &[(&str, &str)]) {
    let parameters = "int i, int j, boolean c, boolean d, long l, int[] a, int[][] m, \
                      boolean[] z, String s, Object o, double r";
    for (statement, expected) in rows {
        assert_eq!(
            token_lines(
                &format!("static void t({parameters}) {{"),
                statement,
                "}",
                "t"
            ),
            *expected,
            "{statement}"
        );
    }
}

#[test]
fn conditional_operands_are_anchored_at_their_operator_or_first_token() {
    assert_statement_lines(&[
        (
            "i = c ? 1 : j ;",
            "2:c 1c 99 | 4:1 04 a7 | 6:j 1b 3b | 8:} b1",
        ),
        (
            "o = c ? \"x\" : null ;",
            "2:c 1c 99 | 4:\"x\" 12 a7 | 6:null 01 3a | 8:} b1",
        ),
        (
            "r = c ? 1.5 : 2f ;",
            "2:c 1c 99 | 4:1.5 14 a7 | 6:2f 14 39 | 8:} b1",
        ),
        (
            "d = c ? false : e ;",
            "2:c 1c 99 | 4:false 03 a7 | 6:e b2 3e | 8:} b1",
        ),
        (
            "i = c ? 'x' : ( j ) ;",
            "2:c 1c 99 | 4:'x' 10 a7 | 6:( 1b 3b | 10:} b1",
        ),
        (
            "i = c ? - j : ~ j ;",
            "2:c 1c 99 | 4:- 1b 74 a7 | 7:~ 1b 02 82 3b | 10:} b1",
        ),
        (
            "i = c ? + j : ( int ) l ;",
            "2:c 1c 99 | 4:+ 1b a7 | 7:( 16 88 3b | 12:} b1",
        ),
        (
            "i = c ? ++ j : -- j ;",
            "2:c 1c 99 | 4:++ 84 1b a7 | 7:-- 84 1b 3b | 10:} b1",
        ),
        (
            "i = c ? j ++ : j -- ;",
            "2:c 1c 99 | 5:++ 1b 84 a7 | 8:-- 1b 84 3b | 10:} b1",
        ),
        (
            "i = c ? - 2147483648 : 0 ;",
            "2:c 1c 99 | 4:- 12 a7 | 7:0 03 3b | 9:} b1",
        ),
        (
            "l = c ? - 9223372036854775808L : 0L ;",
            "2:c 1c 99 | 4:- 14 a7 | 7:0L 09 37 | 9:} b1",
        ),
        (
            "i = c ? j + 1 : j / i ;",
            "2:c 1c 99 | 5:+ 1b 04 60 a7 | 9:/ 1b 1a 6c 3b | 12:} b1",
        ),
        (
            "d = c ? i < j : d && e ;",
            "2:c 1c 99 | 5:< 1a 1b a2 04 a7 03 a7 | 9:&& 1d 99 b2 99 04 a7 03 3e | 12:} b1",
        ),
        (
            "d = c ? ! d : i == j ;",
            "2:c 1c 99 | 4:! 1d 9a 04 a7 03 a7 | 8:== 1a 1b a0 04 a7 03 3e | 11:} b1",
        ),
        (
            "i = c ? j = 1 : ( j += 2 ) ;",
            "2:c 1c 99 | 5:= 04 59 3c a7 | 8:( 84 1b 3b | 14:} b1",
        ),
        (
            "i = c ? d ? 1 : 2 : 3 ;",
            "2:c 1c 99 | 4:d 1d 99 | 6:1 04 a7 | 8:2 05 a7 | 10:3 06 3b | 12:} b1",
        ),
        (
            "i = c ? a [ 0 ] : m [ 0 ] [ 1 ] ;",
            "2:c 1c 99 | 5:[ 19 03 2e a7 | 13:[ 19 03 32 04 2e 3b | 17:} b1",
        ),
        (
            "i = c ? a . length : L . f ;",
            "2:c 1c 99 | 5:. 19 be a7 | 9:. b2 3b | 12:} b1",
        ),
        (
            "i = c ? g ( 1 ) : L . g ( 2 ) ;",
            "2:c 1c 99 | 5:( 04 b8 a7 | 12:( 05 b8 3b | 16:} b1",
        ),
        (
            "a = c ? new int [ 1 ] : new int [ ] { 2 } ;",
            "2:c 1c 99 | 4:new 04 bc a7 | 10:new 04 bc 59 03 05 4f 3a | 18:} b1",
        ),
        (
            "i = a [ 0 ] > j ? 1 : 2 ;",
            "6:> 19 03 2e 1b a4 | 9:1 04 a7 | 11:2 05 3b | 13:} b1",
        ),
    ]);
}

#[test]
fn conditional_lowerings_mark_what_they_evaluate() {
    assert_statement_lines(&[
        ("i = ! T ? 2 : T ? j / i : 2 ;", "0:i 1b 1a 6c 3b | 15:} b1"),
        (
            "i = d || T ? j / i : 2 ;",
            "3:|| 1d 9a | 7:/ 1b 1a 6c 3b | 12:} b1",
        ),
        (
            "i = d && ! T ? 1 : j / i ;",
            "3:&& 1d 99 | 10:/ 1b 1a 6c 3b | 13:} b1",
        ),
        (
            "d = false || ( c ? z [ 0 ] : e ) ;",
            "5:c 1c 99 | 8:[ 19 03 33 a7 | 12:e b2 3e | 15:} b1",
        ),
        (
            "d = T && ( c ? z [ 0 ] : e ) ;",
            "5:c 1c 99 | 8:[ 19 03 33 a7 | 12:e b2 3e | 15:} b1",
        ),
        (
            "d = ! ( c ? z [ 0 ] : e ) ;",
            "0:d 1c 99 19 03 33 9a a7 b2 9a 04 a7 03 3e | 14:} b1",
        ),
        (
            "d = d && ( c ? z [ 0 ] : e ) ;",
            "0:d 1d 99 1c 99 19 03 33 99 a7 b2 99 04 a7 03 3e | 15:} b1",
        ),
        (
            "i = ( c ? d : e ) ? 1 : 2 ;",
            "2:( 1c 99 1d 99 a7 b2 99 | 10:1 04 a7 | 12:2 05 3b | 14:} b1",
        ),
        (
            "if ( c ? z [ 0 ] : e ) f = 1 ;",
            "0:if 1c 99 19 03 33 99 a7 b2 99 | 11:f 04 b3 | 15:} b1",
        ),
        (
            "if ( c ? d ? e : z [ 0 ] : e ) f = 1 ;",
            "0:if 1c 99 1d 99 b2 99 a7 19 03 33 99 a7 b2 99 | 15:f 04 b3 | 19:} b1",
        ),
        (
            "while ( c ? z [ 0 ] : e ) f = 1 ;",
            "1:( 1c 99 19 03 33 99 a7 b2 99 | 11:f 04 b3 a7 | 15:} b1",
        ),
    ]);
}

#[test]
fn calls_mark_their_parenthesis_after_the_arguments() {
    assert_statement_lines(&[
        ("g ( j / i ) ;", "0:g 1b 1a 6c | 1:( b8 57 | 7:} b1"),
        (
            "L . g ( g ( 1 ) ) ;",
            "0:L 04 | 5:( b8 | 3:( b8 57 | 10:} b1",
        ),
        ("i = g ( 1 ) / j ;", "0:i 04 | 3:( b8 1b 6c 3b | 9:} b1"),
        (
            "System . out . println ( a [ 0 ] ) ;",
            "0:System b2 19 03 2e | 5:( b6 | 12:} b1",
        ),
        (
            "System . out . print ( 'x' ) ;",
            "0:System b2 10 | 5:( b6 | 9:} b1",
        ),
        (
            "o = m . clone ( ) [ 0 ] ;",
            "0:o 19 | 5:( b6 c0 03 32 3a | 11:} b1",
        ),
        ("a . clone ( ) ;", "0:a 19 | 3:( b6 57 | 6:} b1"),
    ]);
}

#[test]
fn loop_conditions_and_switch_selectors_have_their_own_lines() {
    assert_statement_lines(&[
        (
            "while ( a [ 0 ] > 0 ) i ++ ;",
            "1:( 19 03 2e 9e | 9:i 84 a7 | 12:} b1",
        ),
        (
            "do i ++ ; while ( a [ 0 ] > 0 ) ;",
            "1:i 84 | 5:( 19 03 2e 9d | 14:} b1",
        ),
        ("do { } while ( true ) ;", "4:( a7"),
        ("while ( true ) ;", "0:while a7"),
        // The jump back has no line of its own, and the `break` before it no code.
        (
            "while ( d ) { f ++ ; L : break L ; }",
            "1:( 1d 99 | 5:f b2 04 60 b3 | 10:break a7 | 14:} b1",
        ),
        (
            "for ( ; i < j ; ) f ++ ;",
            "4:< 1a 1b a2 | 8:f b2 04 60 b3 a7 | 11:} b1",
        ),
        (
            "for ( ; d ; ) f ++ ;",
            "3:d 1d 99 | 6:f b2 04 60 b3 a7 | 9:} b1",
        ),
        (
            "for ( long x : h ( a ) ) f ++ ;",
            "5:h 19 | 6:( b8 | 5:h 3a 19 be 36 03 36 15 15 a2 19 15 32 b6 85 37 | 10:f b2 04 60 b3 | 5:h 84 a7 | 13:} b1",
        ),
        (
            "for ( int x : a ) return ;",
            "5:a 19 3a 19 be 36 03 36 15 15 a2 19 15 2e 36 | 7:return b1 | 9:} b1",
        ),
        (
            "for ( ; ( d ) ; ) f ++ ;",
            "3:( 1d 99 | 8:f b2 04 60 b3 a7 | 11:} b1",
        ),
        (
            "for ( ; ( boolean ) d ; ) f ++ ;",
            "3:( 1d 99 | 9:f b2 04 60 b3 a7 | 12:} b1",
        ),
        (
            "for ( ; ! d ; ) f ++ ;",
            "3:! 1d 9a | 7:f b2 04 60 b3 a7 | 10:} b1",
        ),
        (
            "for ( ; d && e ; ) f ++ ;",
            "4:&& 1d 99 b2 99 | 8:f b2 04 60 b3 a7 | 11:} b1",
        ),
        (
            "for ( ; z [ 0 ] ; ) f ++ ;",
            "4:[ 19 03 33 99 | 9:f b2 04 60 b3 a7 | 12:} b1",
        ),
        (
            "for ( ; L . e ; ) f ++ ;",
            "4:. b2 99 | 8:f b2 04 60 b3 a7 | 11:} b1",
        ),
        (
            "for ( ; b ( ) ; ) f ++ ;",
            "4:( b8 99 | 8:f b2 04 60 b3 a7 | 11:} b1",
        ),
        (
            "for ( ; d = c ; ) f ++ ;",
            "4:= 1c 59 3e 99 | 8:f b2 04 60 b3 a7 | 11:} b1",
        ),
        (
            "for ( ; d &= c ; ) f ++ ;",
            "4:&= 1d 1c 7e 59 3e 99 | 8:f b2 04 60 b3 a7 | 11:} b1",
        ),
        (
            "for ( ; c ? d : e ; ) f ++ ;",
            "4:? 1c 99 1d 99 a7 b2 99 | 10:f b2 04 60 b3 a7 | 13:} b1",
        ),
        (
            "switch ( g ( i ) ) { case 1 : f = 1 ; }",
            "0:switch 1a | 3:( b8 aa | 11:f 04 b3 | 16:} b1",
        ),
        (
            "switch ( c ? s : q ( s ) ) { default : f = 1 ; }",
            "2:c 1c 99 | 4:s 19 a7 | 7:( 19 b8 | 0:switch b8 57 | 14:f 04 b3 | 19:} b1",
        ),
        (
            "switch ( c ? s : q ( s ) ) { case \"x\" : f = 1 ; }",
            "2:c 1c 99 | 4:s 19 a7 | 7:( 19 b8 | 0:switch 59 3a b6 aa 19 12 b6 9a a7 | 15:f 04 b3 | 20:} b1",
        ),
    ]);
}

#[test]
fn a_catch_clause_starts_on_its_line() {
    assert_statement_lines(&[(
        "try { return ; } catch ( RuntimeException e ) { i = 1 ; }",
        "2:return b1 | 5:catch 3a | 11:i 04 3b | 16:} b1",
    )]);
}

#[test]
fn static_field_initializers_mark_calls_and_conditionals() {
    for (field, expected) in [
        (
            "static int x = g ( 1 ) / f , y = 1 / f ;",
            "2:x 04 | 5:( b8 b2 6c b3 | 11:y 04 b2 6c b3 b1",
        ),
        (
            "static int x = e ? g ( 1 ) : 1 / f ;",
            "4:e b2 99 | 7:( 04 b8 a7 | 12:/ 04 b2 6c b3 | 2:x b1",
        ),
    ] {
        assert_eq!(token_lines("", field, "", "<clinit>"), expected, "{field}");
    }
}

#[test]
fn constructors_mark_their_brace_or_constructor_call_and_then_each_initializer() {
    for (members, expected) in [
        ("L ( int a ) { f = a ; }", "5:{ 2a b7 | 6:f 1b b3 | 10:} b1"),
        (
            "L ( ) { super ( ) ; f = 1 ; }",
            "4:super 2a | 5:( b7 | 8:f 04 b3 | 12:} b1",
        ),
        (
            "protected int x = 1 , y = g ( 2 ) ; long z = x / y ; L ( ) { f = 1 ; }",
            "23:{ 2a b7 | 0:protected 2a 04 b5 2a 05 | 9:( b8 b5 | 13:long 2a 2a b4 2a b4 6c 85 b5 | 24:f 04 b3 | 28:} b1",
        ),
        (
            "private int x = e ? g ( 1 ) : 1 / f ; L ( ) { }",
            "18:{ 2a b7 | 0:private 2a | 4:e b2 99 | 7:( 04 b8 a7 | 12:/ 04 b2 6c b5 | 19:} b1",
        ),
        (
            "L ( ) { } { f = 1 ; { int t = g ( 2 ) ; } }",
            "3:{ 2a b7 | 6:f 04 b3 | 12:t 05 | 15:( b8 3c | 4:} b1",
        ),
        (
            "L ( int a ) { this ( e ? 1 : g ( a ) , 2 ) ; f = 3 ; } L ( int a , int b ) { }",
            "6:this 2a | 8:e b2 99 | 10:1 04 a7 | 13:( 1b b8 05 | 7:( b7 | 20:f 06 b3 | 24:} b1",
        ),
    ] {
        assert_eq!(
            token_lines("", members, "", "<init>"),
            expected,
            "{members}"
        );
    }
}

#[test]
fn object_expressions_mark_only_method_calls_and_conditional_operands() {
    for (before, rows) in [
        (
            "L(int a) {} L(L a, int b) {} int h; static L s; L n; static final int K = 1; \
             L w(int x) { return this; } \
             static void t(L p, int i, boolean c, Object o, String z) {",
            &[
                (
                    "p = new L ( g ( i ) ) ;",
                    "0:p bb 59 1b | 6:( b8 b7 4b | 11:} b1",
                ),
                (
                    "new L ( new L ( g ( i ) ) , c ? 1 : i ) ;",
                    "0:new bb 59 bb 59 1b | 7:( b8 b7 | 12:c 1c 99 | 14:1 04 a7 | 16:i 1b b7 57 | 19:} b1",
                ),
                ("p . h = g ( i ) ;", "0:p 2a 1b | 5:( b8 b5 | 9:} b1"),
                ("p . h += 1 / i ;", "0:p 2a 59 b4 04 1b 6c 60 b5 | 8:} b1"),
                ("p . n . h ++ ;", "0:p 2a b4 59 b4 04 60 b5 | 7:} b1"),
                (
                    "i = c ? p . h : p . n . h ;",
                    "2:c 1c 99 | 5:. 2a b4 a7 | 11:. 2a b4 b4 3c | 14:} b1",
                ),
                (
                    "p = c ? new L ( 1 ) : p ;",
                    "2:c 1c 99 | 4:new bb 59 04 b7 a7 | 10:p 2a 4b | 12:} b1",
                ),
                (
                    "p . w ( 1 ) . w ( i ) . h = 2 ;",
                    "0:p 2a 04 | 3:( b6 1b | 8:( b6 05 b5 | 16:} b1",
                ),
                (
                    "z = z + p + o . toString ( ) ;",
                    "0:z 19 2a b8 2d | 9:( b6 ba 3a | 12:} b1",
                ),
                ("o += z + p ;", "0:o 2d b8 19 2a b8 ba 4e | 6:} b1"),
                (
                    "i = p . w ( 1 ) . K ;",
                    "0:i 2a 04 | 5:( b6 57 04 3c | 11:} b1",
                ),
                (
                    "p . w ( 1 ) . s = p ;",
                    "0:p 2a 04 | 3:( b6 57 2a b3 | 11:} b1",
                ),
                (
                    "if ( p . h == i ) p = null ;",
                    "0:if 2a b4 1b a0 | 8:p 01 4b | 12:} b1",
                ),
            ][..],
        ),
        (
            "int h; boolean z; L w() { return this; } void t(boolean c) {",
            &[
                ("w ( ) . w ( ) ;", "0:w 2a | 1:( b6 | 5:( b6 57 | 8:} b1"),
                ("if ( z ) h = 1 ;", "0:if 2a b4 99 | 4:h 2a 04 b5 | 8:} b1"),
                (
                    "while ( this . z ) h ++ ;",
                    "1:( 2a b4 99 | 6:h 2a 59 b4 04 60 b5 a7 | 9:} b1",
                ),
                (
                    "L p = c ? this : w ( ) ;",
                    "3:c 1b 99 | 5:this 2a a7 | 8:( 2a b6 4d | 11:} b1",
                ),
            ],
        ),
    ] {
        for (statement, expected) in rows {
            assert_eq!(
                token_lines(before, statement, "}", "t"),
                *expected,
                "{statement}"
            );
        }
    }
}

#[test]
fn the_implicit_constructor_marks_the_class_keyword_and_each_initializer() {
    let bytes = compile("public\nclass L {\nint x =\n1;\n}", "L.java").expect("class compiles");
    let class = decode_full_class(&bytes);
    let [constructor] = &class.methods[..] else {
        panic!("expected only the implicit constructor");
    };
    assert_eq!(constructor.lines.as_deref(), Some(&[(0, 2), (4, 3)][..]));
}
