public class BlockScopingAndSlots {
    public static void main(String[] args) {
        ;
        {}
        int x = 3, y = 7;
        if (x < y) ; else ;
        if (x > y) ; else {
            int onlyElse = x + y;
            System.out.println(onlyElse);
        }

        // Multi-declarators referencing and branching on earlier declarators.
        int a = 1, b = a + 2, c;
        c = a + b + 4;
        int p = (x < y ? 10 : 20), q = (p < 15 ? p + 1 : p + 2);
        System.out.println(a);
        System.out.println(b);
        System.out.println(c);
        System.out.println(p);
        System.out.println(q);

        // Nested blocks and sibling scopes reusing names and physical slots across categories.
        {
            int v = 11;
            {
                long innerLong = 100L;
                if (v < 20) {
                    double innerDouble = 2.5;
                    System.out.println(innerLong + innerDouble);
                } else {
                    float innerFloat = 3.25f;
                    System.out.println(innerLong + innerFloat);
                }
            }
            System.out.println(v);
        }
        {
            long v = 5_000_000_001L;
            if (v > 0L) {
                int branchInt = 19;
                System.out.println(v + branchInt);
            } else {
                double branchDouble = 4.5;
                System.out.println(v + branchDouble);
            }
        }
        {
            double v = 6.75;
            if (v < 0.0) {
                long negLong = 99L;
                System.out.println(negLong);
            } else {
                float posFloat = 1.25f;
                System.out.println(v + posFloat);
            }
        }
        {
            float v = 9.5f;
            System.out.println(v);
        }

        // Same-PC branch merge: trailing inner `if` lands on the exact same
        // bytecode PC as the enclosing `if` with category-2 locals in sibling slots.
        int keep = 42;
        if (x < y) {
            long cat2 = 900_000_000_001L;
            if (cat2 > 10L) {
                System.out.println(cat2 + keep);
            }
        }
        if (x > y) {
            double altCat2 = 3.5;
            if (altCat2 > 1.0) {
                System.out.println(altCat2 + keep);
            }
        } else {
            long elseCat2 = 77L;
            if (elseCat2 > 0L) {
                System.out.println(elseCat2 + keep);
            }
        }
        System.out.println(keep);
    }
}
