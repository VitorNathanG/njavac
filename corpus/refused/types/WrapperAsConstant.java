public class WrapperAsConstant {
    static final Integer ONE = 1;

    static void m(int i) {
        switch (i) {
            case ONE: // error: NJS0001
        }
    }
}
