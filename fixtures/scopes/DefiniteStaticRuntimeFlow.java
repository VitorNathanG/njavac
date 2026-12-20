public class DefiniteStaticRuntimeFlow {
    public static void main(String[] args) {
        boolean rtTrue = true;
        boolean rtFalse = false;

        int tInt;
        boolean tBool;
        long tLong;
        double tDouble;
        if (rtTrue || true) {
            tInt = 11;
            tBool = true;
            tLong = 5000000011L;
            tDouble = 1.5;
        } else {
            System.out.println(tInt);
            System.out.println(tBool);
            System.out.println(tLong);
            System.out.println(tDouble);
        }
        System.out.println(tInt);
        System.out.println(tBool);
        System.out.println(tLong);
        System.out.println(tDouble);

        int fInt;
        boolean fBool;
        long fLong;
        double fDouble;
        if (rtFalse || true) {
            fInt = 22;
            fBool = false;
            fLong = -5000000022L;
            fDouble = -2.25;
        } else {
            System.out.println(fInt);
            System.out.println(fBool);
            System.out.println(fLong);
            System.out.println(fDouble);
        }
        System.out.println(fInt);
        System.out.println(fBool);
        System.out.println(fLong);
        System.out.println(fDouble);

        int aTrueInt;
        boolean aTrueBool;
        long aTrueLong;
        double aTrueDouble;
        if (rtTrue && false) {
            System.out.println(aTrueInt);
            System.out.println(aTrueBool);
            System.out.println(aTrueLong);
            System.out.println(aTrueDouble);
        } else {
            aTrueInt = 33;
            aTrueBool = true;
            aTrueLong = 5000000033L;
            aTrueDouble = 3.75;
        }
        System.out.println(aTrueInt);
        System.out.println(aTrueBool);
        System.out.println(aTrueLong);
        System.out.println(aTrueDouble);

        int aFalseInt;
        boolean aFalseBool;
        long aFalseLong;
        double aFalseDouble;
        if (rtFalse && false) {
            System.out.println(aFalseInt);
            System.out.println(aFalseBool);
            System.out.println(aFalseLong);
            System.out.println(aFalseDouble);
        } else {
            aFalseInt = 44;
            aFalseBool = false;
            aFalseLong = -5000000044L;
            aFalseDouble = -4.125;
        }
        System.out.println(aFalseInt);
        System.out.println(aFalseBool);
        System.out.println(aFalseLong);
        System.out.println(aFalseDouble);
    }
}
