public class ReferenceTypesAndNull {
    static String defaultStr;
    static Object defaultObj;

    static {
        // Forward qualified reads distinguish ConstantValue fields from <clinit> fields.
        System.out.println(ReferenceTypesAndNull.CONST_STR);
        System.out.println(ReferenceTypesAndNull.CONST_COND);
        System.out.println(ReferenceTypesAndNull.CONST_STR_EQ);
        System.out.println(ReferenceTypesAndNull.CONST_STR_NE);
        System.out.println(ReferenceTypesAndNull.FWD_A);
        System.out.println(ReferenceTypesAndNull.FWD_B);
        System.out.println(ReferenceTypesAndNull.NONCONST_OBJ);
        System.out.println(ReferenceTypesAndNull.NONCONST_COND);
        System.out.println(ReferenceTypesAndNull.CYCLIC_A);
        System.out.println(ReferenceTypesAndNull.CYCLIC_B);
    }

    static final String CONST_STR = "const";
    static final String CONST_COND = true ? "yes" : "no";
    static final boolean CONST_STR_EQ = "a" == "a";
    static final boolean CONST_STR_NE = "a" != "b";
    static final String FWD_A = ReferenceTypesAndNull.FWD_B;
    static final String FWD_B = "fwd";
    static final Object NONCONST_OBJ = "obj";
    static final String NONCONST_COND = true ? "live" : null;
    static final String BLANK_STR;
    static final Object BLANK_OBJ;
    static final String CYCLIC_A = ReferenceTypesAndNull.CYCLIC_B;
    static final String CYCLIC_B = true ? "cyc" : ReferenceTypesAndNull.CYCLIC_A;

    static int mainDepth;
    static Object savedArgs;
    static int sideEffects;

    static {
        BLANK_STR = "blank_s";
        BLANK_OBJ = "blank_o";
    }

    static String nextSideEffect(String value) {
        sideEffects++;
        return value;
    }

    static void overloaded(Object o) {
        System.out.print("overloaded(Object):");
        if (o == null) {
            System.out.println("null");
        } else if (o == savedArgs) {
            System.out.println("args");
        } else {
            System.out.println(o);
        }
    }

    static void overloaded(String s) {
        System.out.print("overloaded(String):");
        System.out.println(s);
    }

    static void main(Object o) {
        System.out.print("main(Object):");
        if (o == savedArgs) {
            System.out.println("args");
        } else {
            System.out.println(o);
        }
    }

    static boolean equals(String s) {
        return s == CONST_STR;
    }

    static String countdown(int n, String acc) {
        if (n <= 0) {
            return acc;
        }
        return countdown(n - 1, acc);
    }

    static Object widenStr(String s) {
        return s;
    }

    static String retNull(boolean c) {
        return c ? null : null;
    }

    static void takeString(String s) {
        System.out.println(s);
    }

    static void takeStringInt(String s, int n) {
        System.out.print(s);
        System.out.print(":");
        System.out.println(n);
    }

    static void takeStringBool(String s, boolean b) {
        System.out.print(s);
        System.out.print(":");
        System.out.println(b);
    }

    static void takeObjStr(Object o, String s) {
        if (o == savedArgs) {
            System.out.print("args");
        } else {
            System.out.print(o);
        }
        System.out.print(":");
        System.out.println(s);
    }

    static void takeObj(Object o) {
        if (o == savedArgs) {
            System.out.println("obj:args");
        } else {
            System.out.println(o);
        }
    }

    static boolean flag(int k) {
        return (k & 1) != 0;
    }

    public static void main(String[] args) {
        if (mainDepth > 0) {
            System.out.print("main(String[]):");
            System.out.println(args == null ? "null" : "nonnull");
            return;
        }
        mainDepth = 1;
        savedArgs = args;

        // Default and initialized static fields.
        System.out.println(defaultStr);
        System.out.println(defaultObj);
        System.out.println(CONST_STR);
        System.out.println(CONST_COND);
        System.out.println(CONST_STR_EQ);
        System.out.println(CONST_STR_NE);
        System.out.println(FWD_A);
        System.out.println(FWD_B);
        System.out.println(NONCONST_OBJ);
        System.out.println(NONCONST_COND);
        System.out.println(BLANK_STR);
        System.out.println(BLANK_OBJ);
        System.out.println(CYCLIC_A);
        System.out.println(CYCLIC_B);

        // Locals: mutable, final, blank final, multi-declarator, for header, sibling scopes.
        String a = "alpha", b, c = null;
        b = "beta";
        final String fa = "final_a";
        final String fb;
        fb = "final_b";
        final Object fo = fa;
        Object o1 = a, o2 = null;
        System.out.println(a);
        System.out.println(b);
        System.out.println(c);
        System.out.println(fa);
        System.out.println(fb);
        System.out.println(fo);
        System.out.println(o1);
        System.out.println(o2);

        for (String step = "once"; step != null; step = null) {
            System.out.println(step);
        }
        {
            String scoped = "scope1";
            System.out.println(scoped);
        }
        {
            Object scoped = "scope2";
            System.out.println(scoped);
        }

        // Statement-position reference call (POP), overloads, widening, recursion, and equals(String).
        nextSideEffect("stmt_drop");
        System.out.println(sideEffects);
        overloaded(null);
        overloaded("lit");
        overloaded(o1);
        overloaded(args);
        System.out.println(equals("const"));
        System.out.println(equals("other"));
        System.out.println(countdown(3, "done"));
        System.out.println(widenStr("wide"));

        // Overloaded main(Object) vs canonical main(String[]).
        main(null);
        main(args);
        Object boxedMain = "via_obj";
        main(boxedMain);
        main(flag(1) ? null : null);

        // Null and reference comparisons in both branch polarities and materialized booleans.
        boolean b0 = a == null;
        boolean b1 = a != null;
        boolean b2 = null == nextSideEffect("se1");
        boolean b3 = null != nextSideEffect(null);
        boolean b4 = null == null;
        boolean b5 = null != null;
        boolean b6 = a == o1;
        boolean b7 = a != b;
        System.out.println(b0);
        System.out.println(b1);
        System.out.println(b2);
        System.out.println(b3);
        System.out.println(b4);
        System.out.println(b5);
        System.out.println(b6);
        System.out.println(b7);
        System.out.println(sideEffects);

        if (null == nextSideEffect(null)) {
            System.out.println("if_null_hit");
        }
        if (a != null && a == o1 && a != b) {
            System.out.println("if_acmp_hit");
        }
        if (!(a == null) && !(c != null) && ((null) != a) && !(a == (null))) {
            System.out.println("neg_null_hit");
        }
        if (!(c == null)) {
            System.out.println("neg_null_bad");
        } else {
            System.out.println("neg_null_else");
        }
        if (!(a != null)) {
            System.out.println("neg_nonnull_bad");
        } else {
            System.out.println("neg_nonnull_else");
        }
        if (!(null == a)) {
            System.out.println("neg_lnull_hit");
        } else {
            System.out.println("neg_lnull_bad");
        }
        if (!(null == c)) {
            System.out.println("neg_lnull_c_bad");
        } else {
            System.out.println("neg_lnull_c_else");
        }
        if (!(null != c)) {
            System.out.println("neg_lnonnull_hit");
        } else {
            System.out.println("neg_lnonnull_bad");
        }
        if (!(null != a)) {
            System.out.println("neg_lnonnull_a_bad");
        } else {
            System.out.println("neg_lnonnull_a_else");
        }
        if ((a == o1) || (b == null)) {
            System.out.println("or_eq_hit");
        }
        if ((a == b) || (b == null)) {
            System.out.println("or_eq_bad");
        } else {
            System.out.println("or_eq_else");
        }
        if ((a != b) || (b == null)) {
            System.out.println("or_ne_hit");
        }
        if ((a != o1) || (b == null)) {
            System.out.println("or_ne_bad");
        } else {
            System.out.println("or_ne_else");
        }
        String doStep = "iter1";
        do {
            System.out.println(doStep);
            doStep = (doStep == "iter1") ? "iter2" : null;
        } while (doStep != null);

        // Reference conditionals, (Null, T) typing, DA/DU joins, and live-null verification frames.
        boolean t = flag(1);
        boolean f = flag(0);
        System.out.println(t ? "t_str" : null);
        System.out.println(f ? "t_str" : null);
        takeString(t ? null : "f_str");
        takeString(f ? null : "f_str");
        takeObj(t ? args : null);
        takeObj(f ? args : null);
        main(t ? args : null);
        takeObj(t ? args : "alt");
        takeObj(f ? args : "alt");
        overloaded(t ? o1 : "k");
        overloaded(f ? "k" : o1);

        String rda;
        takeString(t ? (rda = "rda_t") : (rda = "rda_f"));
        System.out.println(rda);
        String rarm;
        takeString(t ? (rarm = "rarm_t") : "rarm_f");

        takeString(t ? null : null);
        takeString(retNull(f));
        takeStringInt(null, t ? 1 : 2);
        takeStringInt(null, f ? 1 : 2);
        takeStringBool(null, t && f);
        takeStringBool(null, t && t);
        takeStringInt(t ? "a" : null, f ? 1 : 2);
        takeStringInt(f ? "a" : null, t ? 1 : 2);
        takeObjStr(t ? args : "alt", f ? "x" : "y");
        takeObjStr(f ? args : "alt", t ? "x" : "y");

        // Nested shared-merge conditionals exercising stack lattice meets.
        for (int mask = 0; mask < 4; mask++) {
            boolean c1 = (mask & 1) != 0;
            boolean c2 = (mask & 2) != 0;
            takeObj(c1 ? args : (c2 ? "b" : null));
            takeObj(c1 ? (c2 ? "a" : null) : args);
            takeString(c1 ? "a" : (c2 ? null : null));
        }

        // Value-position reference local and static-field assignments on empty and live stacks.
        Object mut = "init";
        takeObj(f ? (mut = null) : "k");
        System.out.println(mut);
        takeObj(t ? (mut = null) : "k");
        System.out.println(mut);
        mut = "before_live";
        takeObjStr(mut = null, t ? "x" : "y");
        System.out.println(mut);
        System.out.println(mut = "assigned");
        System.out.println(mut);
        System.out.println(mut = null);
        System.out.println(mut);
        System.out.println(defaultStr = "sf_val");
        System.out.println(defaultStr);
        System.out.println((mut = "L") == (mut = "R"));
        System.out.println(mut);
        String chainDst = (b = "chained");
        System.out.println(chainDst);
        System.out.println(b);

        // Constant String definite assignment (==, !=, and static final boolean ConstantValue).
        int da1;
        if ("same" == "same") {
            da1 = 101;
        }
        int da2;
        if (fa == "final_a") {
            da2 = 202;
        }
        int da3;
        if ("a" != "b") {
            da3 = 303;
        }
        int da4;
        if (CONST_STR_EQ && CONST_STR_NE) {
            da4 = 404;
        }
        System.out.println(da1);
        System.out.println(da2);
        System.out.println(da3);
        System.out.println(da4);

        // args subtyping, comparisons, and null reassignment without printing non-null args.
        Object argsAsObj = args;
        System.out.println(argsAsObj == args);
        System.out.println(args == null);
        System.out.println(args != null);
        args = args;
        System.out.println(args == savedArgs);
        args = null;
        System.out.println(args);

        // System.out.println() and print/println overloads across all supported types.
        System.out.println();
        String nullStr = null;
        Object nullObj = null;
        System.out.print(true);
        System.out.print('Z');
        System.out.print((byte) 1);
        System.out.print((short) 2);
        System.out.print(3);
        System.out.print(4L);
        System.out.print(5.5f);
        System.out.print(6.25);
        System.out.print("S");
        System.out.print(nullStr);
        System.out.print(nullObj);
        System.out.println();

        // Variable namespace does not shadow Object or String type names.
        int String = 11;
        int Object = 22;
        String ns = "namespace_ok";
        Object no = ns;
        System.out.println(String + Object);
        System.out.println(no);
    }
}
