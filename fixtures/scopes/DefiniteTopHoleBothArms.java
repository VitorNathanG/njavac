public class DefiniteTopHoleBothArms {
    public static void main(String[] args) {
        int flag = 1;
        int holeI1;
        byte holeB1;
        boolean holeZ1;
        long holeL1;
        double holeD1;
        int tailI1 = 11;
        long tailL1 = 22L;
        if (flag > 0) {
            holeI1 = 101;
            holeB1 = -5;
            holeZ1 = true;
            holeL1 = 5000000001L;
            holeD1 = 1.25;
        } else {
            holeI1 = 202;
            holeB1 = 7;
            holeZ1 = false;
            holeL1 = -5000000002L;
            holeD1 = -2.5;
        }
        System.out.println(holeI1);
        System.out.println(holeB1);
        System.out.println(holeZ1);
        System.out.println(holeL1);
        System.out.println(holeD1);
        System.out.println(tailI1);
        System.out.println(tailL1);

        int holeI2;
        byte holeB2;
        boolean holeZ2;
        long holeL2;
        double holeD2;
        int tailI2 = 33;
        long tailL2 = 44L;
        if (flag < 0) {
            holeI2 = 303;
            holeB2 = 9;
            holeZ2 = true;
            holeL2 = 6000000003L;
            holeD2 = 3.75;
        } else {
            holeI2 = 404;
            holeB2 = -12;
            holeZ2 = false;
            holeL2 = -6000000004L;
            holeD2 = -4.5;
        }
        System.out.println(holeI2);
        System.out.println(holeB2);
        System.out.println(holeZ2);
        System.out.println(holeL2);
        System.out.println(holeD2);
        System.out.println(tailI2);
        System.out.println(tailL2);
    }
}
